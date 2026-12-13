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

/// What a control drawn by the kit shows: an OFF/ON toggle and its state, or the
/// chosen one of a set (a solid chip).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Toggle(bool),
    Chosen,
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
    pub(crate) fn mark(_: (f32, f32, f32, f32), _: super::Mark) {}
    pub(crate) fn recording() -> bool {
        false
    }
    pub fn record() {}
}

#[cfg(feature = "reader")]
mod imp {
    use super::{Ask, Mark};
    use accesskit::{
        Action, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node, NodeId,
        Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
    };
    use std::cell::RefCell;
    use std::os::fd::OwnedFd;
    use std::sync::{Arc, Mutex};

    /// A run of text drawn this frame: x, y, w, h (canvas pixels), the text.
    type Run = (f32, f32, f32, f32, String);

    /// A kit control's rectangle (canvas pixels) and what it shows.
    type Marked = ((f32, f32, f32, f32), Mark);

    thread_local! {
        static RUNS: RefCell<Option<(Vec<Run>, Vec<Marked>)>> = const { RefCell::new(None) };
    }

    /// Make or drop `r` after the screen reader setting changed (the theme watch fired).
    pub fn sync(r: &mut Option<Reader>, name: &str) {
        if crate::a11y::A11y::load().reader != r.is_some() {
            *r = Reader::new(name);
        }
    }

    /// Start noting the text drawn on this thread, until the next [`Reader::update`].
    pub fn record() {
        RUNS.with(|r| *r.borrow_mut() = Some(Default::default()));
    }
    pub(crate) fn recording() -> bool {
        RUNS.with(|r| r.borrow().is_some())
    }
    pub(crate) fn note(x: f32, y: f32, w: f32, h: f32, s: &str) {
        RUNS.with(|r| {
            if let Some(v) = r.borrow_mut().as_mut() {
                v.0.push((x, y, w, h, s.to_owned()));
            }
        });
    }
    pub(crate) fn mark(rect: (f32, f32, f32, f32), m: Mark) {
        RUNS.with(|r| {
            if let Some(v) = r.borrow_mut().as_mut() {
                v.1.push((rect, m));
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
            let (runs, marks) = RUNS.with(|r| r.borrow_mut().take()).unwrap_or_default();
            let tree = build(&self.name, hits, &runs, &marks, focus);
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
    /// A control holding a toggle is a switch (its OFF/ON text left out), one
    /// holding a chosen chip is selected.
    fn build(
        name: &str,
        hits: &[(f32, f32, f32, f32)],
        runs: &[Run],
        marks: &[Marked],
        focus: Option<usize>,
    ) -> TreeUpdate {
        let rect = |(x, y, w, h): (f32, f32, f32, f32)| Rect {
            x0: x.into(),
            y0: y.into(),
            x1: (x + w).into(),
            y1: (y + h).into(),
        };
        let within = |r: (f32, f32, f32, f32), h: &(f32, f32, f32, f32)| {
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            cx >= h.0 && cx <= h.0 + h.2 && cy >= h.1 && cy <= h.1 + h.3
        };
        let inside = |r: &Run, h: &(f32, f32, f32, f32)| within((r.0, r.1, r.2, r.3), h);
        let toggle = |r: &Run| {
            marks
                .iter()
                .any(|m| matches!(m.1, Mark::Toggle(_)) && inside(r, &m.0))
        };
        // Children in reading order: a control where its first text was drawn
        // (or at the end when it has none), labels where they were drawn.
        let mut order: Vec<NodeId> = Vec::new();
        let mut names = vec![String::new(); hits.len()];
        // Where each control's last run ended: a run that starts there on the same
        // line continues its word (a search match drawn in another colour).
        let mut ends = vec![(f32::MIN, f32::MIN); hits.len()];
        let mut nodes = Vec::new();
        for (k, r) in runs.iter().enumerate().filter(|(_, r)| !toggle(r)) {
            match hits.iter().position(|h| inside(r, h)) {
                Some(i) => {
                    let n = &mut names[i];
                    let (end, y) = ends[i];
                    let gap = (r.0 - end).abs() > r.3 * 0.2 || (r.1 - y).abs() > r.3 * 0.5;
                    if n.is_empty() {
                        order.push(NodeId(2 * i as u64 + 1));
                    } else if gap && !n.ends_with(' ') {
                        n.push(' ');
                    }
                    ends[i] = (r.0 + r.2, r.1);
                    n.push_str(if n.is_empty() || gap {
                        r.4.trim_start()
                    } else {
                        &r.4
                    });
                }
                None if !r.4.trim().is_empty() => {
                    let id = NodeId(2 * (hits.len() + k) as u64 + 2);
                    // A label's text is its value (AT-SPI reads that as its name).
                    let mut n = Node::new(Role::Label);
                    n.set_value(r.4.trim());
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
            let m = marks.iter().find(|m| within(m.0, h)).map(|m| m.1);
            let mut n = Node::new(match m {
                Some(Mark::Toggle(_)) => Role::Switch,
                _ => Role::Button,
            });
            match m {
                Some(Mark::Toggle(on)) => {
                    n.set_toggled(if on { Toggled::True } else { Toggled::False })
                }
                Some(Mark::Chosen) => n.set_selected(true),
                None => {}
            }
            n.set_label(names[i].trim_end());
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
            use super::{Mark, Role, Toggled};
            let runs = vec![
                (0.0, 0.0, 40.0, 10.0, "Title".to_owned()),
                (12.0, 22.0, 10.0, 8.0, "Wi-Fi".to_owned()),
                (30.0, 22.0, 10.0, 8.0, "OFF".to_owned()),
            ];
            let marks = [((28.0, 21.0, 12.0, 10.0), Mark::Toggle(true))];
            let t = super::build("W", &[(10.0, 20.0, 31.0, 12.0)], &runs, &marks, Some(0));
            let ctl = t.nodes.iter().find(|n| n.0.0 == 1).unwrap();
            assert_eq!(ctl.1.label(), Some("Wi-Fi"));
            assert_eq!(ctl.1.role(), Role::Switch);
            assert_eq!(ctl.1.toggled(), Some(Toggled::True));
            let label = t.nodes.iter().find(|n| n.1.role() == Role::Label).unwrap();
            assert_eq!(label.1.value(), Some("Title"));
            let root = t.nodes.iter().find(|n| n.0.0 == 0).unwrap();
            assert_eq!(root.1.children().len(), 2);
            assert_eq!(t.focus.0, 1);
        }

        #[test]
        fn joins_runs_that_touch() {
            // "Fo" highlighted, "cus up" plain, then a separate word further on.
            let runs = vec![
                (10.0, 20.0, 12.0, 10.0, "Fo".to_owned()),
                (22.0, 20.0, 30.0, 10.0, "cus up".to_owned()),
                (70.0, 20.0, 20.0, 10.0, "KEY".to_owned()),
                // "Toggle " then a highlighted "f" of "floating": the space stays.
                (10.0, 40.0, 40.0, 10.0, "Toggle ".to_owned()),
                (50.0, 40.0, 4.0, 10.0, "f".to_owned()),
                (54.0, 40.0, 30.0, 10.0, "loating ".to_owned()),
            ];
            let hits = [(0.0, 15.0, 100.0, 20.0), (0.0, 35.0, 100.0, 20.0)];
            let t = super::build("W", &hits, &runs, &[], None);
            let label = |id| t.nodes.iter().find(|n| n.0.0 == id).unwrap().1.label();
            assert_eq!(label(1), Some("Focus up KEY"));
            assert_eq!(label(3), Some("Toggle floating"));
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
pub(crate) use imp::{mark, note, recording};
