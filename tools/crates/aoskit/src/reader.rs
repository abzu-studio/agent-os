//! Screen reader support: a tool's controls and text as an AT-SPI tree, so Orca
//! can read them and follow the keyboard focus ([`crate::keys`]).
//!
//! Built only with the `reader` feature, which `install.sh` turns on while the
//! `a11y` module is; without it [`Reader`] is an empty type whose `new` returns
//! `None`, so a tool carries no code and spends nothing. With it, a [`Reader`]
//! exists only while the screen reader setting is on.
//!
//! The kit's tools draw their own pixels, so the tree is read off the frame:
//! [`Canvas`](crate::draw::Canvas) notes each run of text it draws while
//! recording, and [`Reader::update`] makes each clickable rectangle a button
//! named by the text inside it, and the rest labels, in drawing order.

/// A screen reader's request: move the focus to control `i`, or press it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Focus(usize),
    Press(usize),
}

#[cfg(not(feature = "reader"))]
mod imp {
    /// Without the `reader` feature: nothing, and never made.
    pub struct Reader(());
    impl Reader {
        pub fn new(_: &str) -> Option<Self> {
            None
        }
        pub fn fd(&self) -> &std::os::fd::OwnedFd {
            unreachable!()
        }
        pub fn take(&mut self) -> Vec<super::Ask> {
            Vec::new()
        }
        pub fn update(&mut self, _: &[(f32, f32, f32, f32)], _: Option<usize>) {}
        pub fn focus(&mut self, _: bool) {}
    }
    pub fn sync(_: &mut Option<Reader>, _: &str) {}
    pub(crate) fn note(_: f32, _: f32, _: f32, _: f32, _: &str) {}
    pub(crate) fn recording() -> bool {
        false
    }
    pub fn record() {}
}

#[cfg(feature = "reader")]
mod imp {
    use super::Ask;
    use accesskit::{
        Action, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node, NodeId,
        Rect, Role, TreeId, TreeInfo, TreeUpdate,
    };
    use std::cell::RefCell;
    use std::os::fd::OwnedFd;
    use std::sync::{Arc, Mutex};

    /// A run of text drawn this frame: x, y, w, h (canvas pixels), the text.
    type Run = (f32, f32, f32, f32, String);

    thread_local! {
        static RUNS: RefCell<Option<Vec<Run>>> = const { RefCell::new(None) };
    }

    /// Make or drop `r` after the screen reader setting changed (the theme watch fired).
    pub fn sync(r: &mut Option<Reader>, name: &str) {
        if crate::a11y::A11y::load().reader != r.is_some() {
            *r = Reader::new(name);
        }
    }

    /// Start noting the text drawn on this thread, until the next [`Reader::update`].
    pub fn record() {
        RUNS.with(|r| *r.borrow_mut() = Some(Vec::new()));
    }
    pub(crate) fn recording() -> bool {
        RUNS.with(|r| r.borrow().is_some())
    }
    pub(crate) fn note(x: f32, y: f32, w: f32, h: f32, s: &str) {
        RUNS.with(|r| {
            if let Some(v) = r.borrow_mut().as_mut() {
                v.push((x, y, w, h, s.to_owned()));
            }
        });
    }

    /// What the adapter's thread shares with the tool: the last tree, the asks
    /// not yet taken, and the pipe that wakes the tool's poll(2).
    struct Shared {
        tree: Option<TreeUpdate>,
        asks: Vec<Ask>,
        wake: OwnedFd,
    }
    struct H(Arc<Mutex<Shared>>);
    impl ActivationHandler for H {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            self.0.lock().ok()?.tree.clone()
        }
    }
    impl ActionHandler for H {
        fn do_action(&mut self, r: ActionRequest) {
            // Controls only: odd ids.
            let id = r.target_node.0;
            if id.is_multiple_of(2) {
                return;
            }
            let i = (id / 2) as usize;
            let a = match r.action {
                Action::Click => Ask::Press(i),
                Action::Focus => Ask::Focus(i),
                _ => return,
            };
            if let Ok(mut s) = self.0.lock() {
                s.asks.push(a);
                let _ = rustix::io::write(&s.wake, &[1]);
            }
        }
    }
    impl DeactivationHandler for H {
        fn deactivate_accessibility(&mut self) {}
    }

    /// One window's tree on the accessibility bus.
    pub struct Reader {
        ad: accesskit_unix::Adapter,
        shared: Arc<Mutex<Shared>>,
        woken: OwnedFd,
        name: String,
    }

    impl Reader {
        /// The reader for a window titled `name`, while the screen reader setting is on.
        pub fn new(name: &str) -> Option<Self> {
            if !crate::a11y::A11y::load().reader {
                return None;
            }
            let (woken, wake) = rustix::pipe::pipe_with(
                rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
            )
            .ok()?;
            let shared = Arc::new(Mutex::new(Shared {
                tree: None,
                asks: Vec::new(),
                wake,
            }));
            let h = || H(shared.clone());
            Some(Reader {
                ad: accesskit_unix::Adapter::new(h(), h(), h()),
                shared,
                woken,
                name: name.to_owned(),
            })
        }

        /// Readable when the screen reader asked for something: poll it, then [`take`](Self::take).
        pub fn fd(&self) -> &OwnedFd {
            &self.woken
        }

        /// The screen reader's asks since the last call.
        pub fn take(&mut self) -> Vec<Ask> {
            let mut b = [0; 64];
            while rustix::io::read(&self.woken, &mut b).is_ok_and(|n| n > 0) {}
            self.shared
                .lock()
                .map(|mut s| std::mem::take(&mut s.asks))
                .unwrap_or_default()
        }

        /// Publish this frame: `hits` are the controls (canvas pixels, in the order
        /// the keyboard reaches them), `focus` the one the keyboard is on. Text
        /// noted since [`record`] names the control it sits in, or is a label.
        pub fn update(&mut self, hits: &[(f32, f32, f32, f32)], focus: Option<usize>) {
            let runs = RUNS.with(|r| r.borrow_mut().take()).unwrap_or_default();
            let tree = build(&self.name, hits, &runs, focus);
            if let Ok(mut s) = self.shared.lock() {
                s.tree = Some(tree.clone());
            }
            self.ad.update_if_active(|| tree);
        }

        /// The window gained or lost the keyboard.
        pub fn focus(&mut self, on: bool) {
            self.ad.update_window_focus_state(on);
        }
    }

    /// Node ids: 0 the window, 2i+1 control i, 2i+2 label i (text outside controls).
    fn build(
        name: &str,
        hits: &[(f32, f32, f32, f32)],
        runs: &[Run],
        focus: Option<usize>,
    ) -> TreeUpdate {
        let rect = |(x, y, w, h): (f32, f32, f32, f32)| Rect {
            x0: x.into(),
            y0: y.into(),
            x1: (x + w).into(),
            y1: (y + h).into(),
        };
        let inside = |r: &Run, h: &(f32, f32, f32, f32)| {
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            cx >= h.0 && cx <= h.0 + h.2 && cy >= h.1 && cy <= h.1 + h.3
        };
        // Children in reading order: a control where its first text was drawn
        // (or at the end when it has none), labels where they were drawn.
        let mut order: Vec<NodeId> = Vec::new();
        let mut names = vec![String::new(); hits.len()];
        let mut nodes = Vec::new();
        for (k, r) in runs.iter().enumerate() {
            match hits.iter().position(|h| inside(r, h)) {
                Some(i) => {
                    let n = &mut names[i];
                    if n.is_empty() {
                        order.push(NodeId(2 * i as u64 + 1));
                    } else {
                        n.push(' ');
                    }
                    n.push_str(r.4.trim());
                }
                None if !r.4.trim().is_empty() => {
                    let id = NodeId(2 * (hits.len() + k) as u64 + 2);
                    let mut n = Node::new(Role::Label);
                    n.set_label(r.4.trim());
                    n.set_bounds(rect((r.0, r.1, r.2, r.3)));
                    nodes.push((id, n));
                    order.push(id);
                }
                None => {}
            }
        }
        for (i, h) in hits.iter().enumerate() {
            let id = NodeId(2 * i as u64 + 1);
            if names[i].is_empty() {
                order.push(id);
            }
            let mut n = Node::new(Role::Button);
            n.set_label(names[i].as_str());
            n.set_bounds(rect(*h));
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            nodes.push((id, n));
        }
        let mut root = Node::new(Role::Window);
        root.set_label(name);
        root.set_children(order);
        nodes.push((NodeId(0), root));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(focus.map_or(0, |i| 2 * i as u64 + 1)),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn names_controls_by_their_text() {
            let runs = vec![
                (0.0, 0.0, 40.0, 10.0, "Title".to_owned()),
                (12.0, 22.0, 10.0, 8.0, "OFF".to_owned()),
                (24.0, 22.0, 10.0, 8.0, "ON".to_owned()),
            ];
            let t = super::build("W", &[(10.0, 20.0, 30.0, 12.0)], &runs, Some(0));
            let ctl = t.nodes.iter().find(|n| n.0.0 == 1).unwrap();
            assert_eq!(ctl.1.label(), Some("OFF ON"));
            let root = t.nodes.iter().find(|n| n.0.0 == 0).unwrap();
            assert_eq!(root.1.children().len(), 2);
            assert_eq!(t.focus.0, 1);
        }
    }
}

pub use imp::{Reader, record, sync};

/// A control's rectangle: x, y, w, h.
type R = (f32, f32, f32, f32);

impl Reader {
    /// Publish a frame from a tool's hit list: `hits` in layout units, `k` canvas
    /// pixels per unit, `hover` the control the keyboard is on.
    pub fn show<H: Copy + PartialEq>(&mut self, hits: &[(R, H)], k: f32, hover: Option<H>) {
        let rects: Vec<R> = hits
            .iter()
            .map(|h| (h.0.0 * k, h.0.1 * k, h.0.2 * k, h.0.3 * k))
            .collect();
        self.update(&rects, hits.iter().position(|h| Some(h.1) == hover));
    }

    /// The screen reader's asks as `hits`' controls: (control, true to press it).
    pub fn asks<H: Copy>(&mut self, hits: &[(R, H)]) -> Vec<(H, bool)> {
        self.take()
            .into_iter()
            .filter_map(|a| {
                let (Ask::Focus(i) | Ask::Press(i)) = a;
                hits.get(i).map(|h| (h.1, matches!(a, Ask::Press(_))))
            })
            .collect()
    }
}
pub(crate) use imp::{note, recording};
