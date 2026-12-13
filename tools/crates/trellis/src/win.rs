//! The window: single-threaded, blocking in poll(2) on the Wayland socket, the theme
//! watch and the pipes of whatever is being listed. The simulation runs paced by frame
//! callbacks only while it settles, a node is dragged or the camera glides; still, or
//! hidden (no callbacks come), it sleeps in poll with no timer at all.

use std::fs::File;
use std::io::{Read, Seek};
use std::time::Instant;

use ab_glyph::FontVec;
use ink::Spring;
use ink::draw::Canvas;
use ink::shm::Pool;
use ink::theme::Theme;
use rustix::event::{PollFd, PollFlags, poll};
use smithay_client_toolkit::reexports::client::{
    Connection, Proxy, QueueHandle, WEnum,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            BTN_LEFT, BTN_RIGHT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler},
};

use xkbcommon::xkb::{self, Keysym};

use crate::cfg::{Cfg, Knob};
use crate::graph::{Graph, Kind, NONE};
use crate::src::{self, Done, Jobs};
use crate::ui::{self, Hit};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const SIZE: (i32, i32) = (1280, 820);
/// The network node's stand-in URL, so it can be found again after a renumbering.
const NET: &str = "trellis:net";

/// The graph and everything about it, apart from the Wayland plumbing.
pub struct State {
    pub g: Graph,
    pub jobs: Jobs,
    pub cam: (f32, f32),
    pub zoom: f32,
    /// Where the camera glides to (Fit), and its springs.
    goal: Option<((f32, f32), f32)>,
    springs: [Spring; 3],
    /// The camera follows the graph as it grows (until panned or zoomed).
    pub follow: bool,
    /// The window in logical pixels.
    pub view: (f32, f32),
    pub sel: Option<usize>,
    pub hover: Option<usize>,
    /// The node lit and its fade.
    lit: Option<usize>,
    glow: Spring,
    pub button: Option<Hit>,
    /// The graph's settings, the panel showing them, and its search field taking keys.
    pub cfg: Cfg,
    pub panel: bool,
    pub typing: bool,
    pub status: String,
    pub theme: Theme,
    pub font: FontVec,
}

impl State {
    pub fn new() -> Res<Self> {
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let host = host.trim();
        Ok(State {
            g: Graph::new(if host.is_empty() {
                "This machine"
            } else {
                host
            }),
            jobs: Jobs::default(),
            cam: (0.0, 0.0),
            zoom: 1.2,
            goal: None,
            springs: [Spring::default(); 3],
            follow: true,
            view: (SIZE.0 as f32, SIZE.1 as f32),
            sel: None,
            hover: None,
            lit: None,
            glow: Spring::default(),
            button: None,
            cfg: Cfg::load(),
            panel: false,
            typing: false,
            status: String::new(),
            theme: Theme::load(),
            font: ink::font("").ok_or("no font found")?,
        })
    }

    /// This machine's places, the network, saved shares; home opens, the network is asked.
    pub fn start(&mut self) {
        for (name, url) in src::places() {
            self.g.add(0, &name, &url, Kind::Place, 0);
        }
        self.g.add(0, "Network", NET, Kind::Net, 0);
        self.shares();
        self.jobs.ls(&src::home().display().to_string());
        self.jobs.find();
    }

    fn net(&self) -> usize {
        self.g.find(NET).unwrap_or(0)
    }

    /// Saved shares under the network node (again after `trellis add`); any new.
    pub fn shares(&mut self) -> bool {
        let net = self.net();
        let mut new = false;
        for (name, url) in src::shares() {
            if self.g.find(&url).is_none() {
                self.g.add(net, &name, &url, Kind::Place, 0);
                new = true;
            }
        }
        new
    }

    /// What finished: show it.
    pub fn take(&mut self) -> bool {
        let done = self.jobs.poll();
        let any = !done.is_empty();
        for d in done {
            match d {
                Done::Ls(url, res) => {
                    let Some(i) = self.g.find(&url) else { continue };
                    match res {
                        Ok(items) if !self.g.n[i].open => {
                            if items.is_empty() {
                                self.status = format!("{} is empty", self.g.n[i].name);
                            }
                            self.g.fill(i, items);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            self.status = format!("{}: {e}", self.g.n[i].name);
                            self.g.n[i].err = Some(e);
                        }
                    }
                }
                Done::Found(found) => {
                    let net = self.net();
                    let saved: Vec<String> =
                        src::shares().iter().map(|s| src::root(&s.1)).collect();
                    let mut new = 0;
                    for (name, url) in found {
                        // A saved share of that machine already stands for it.
                        let host = src::root(&url);
                        if self.g.find(&url).is_none()
                            && !saved.iter().any(|r| {
                                src::remote(r).map(|r| r.host) == src::remote(&host).map(|r| r.host)
                            })
                        {
                            self.g.add(
                                net,
                                &format!("{name} · {}", url.split(':').next().unwrap_or("")),
                                &url,
                                Kind::Place,
                                0,
                            );
                            new += 1;
                        }
                    }
                    self.status = match new {
                        0 => "No new shares found on the network. Add one by address: add share"
                            .into(),
                        n => format!(
                            "{n} share{} found on the network",
                            if n == 1 { "" } else { "s" }
                        ),
                    };
                }
                Done::Got(_, Err(e)) => self.status = e,
                Done::Got(..) => {}
            }
        }
        any
    }

    /// Click or Enter on node `i`.
    pub fn activate(&mut self, i: usize, double: bool) {
        self.sel = Some(i);
        self.status.clear();
        let n = &self.g.n[i];
        match n.kind {
            Kind::Root => self.fit(),
            Kind::Net => self.jobs.find(),
            Kind::More => {
                self.g.more(i);
                (self.sel, self.hover) = (None, None);
            }
            Kind::File if double => {
                let u = n.url.clone();
                self.status = format!("Opening {}…", n.name);
                self.jobs.open(&u);
            }
            Kind::File => {}
            Kind::Dir | Kind::Place if n.open => {
                self.g.close(i);
                self.hover = None;
            }
            Kind::Dir | Kind::Place => {
                if n.err.as_deref().is_some_and(src::locked) {
                    sign_in(&n.url);
                    self.g.n[i].err = None;
                    self.status = "Sign in in the terminal, then open the share again".into();
                } else {
                    let u = n.url.clone();
                    self.g.n[i].err = None;
                    self.jobs.ls(&u);
                }
            }
        }
    }

    /// Open node `i` with its app (folders in the file manager).
    pub fn open(&mut self, i: usize) {
        let n = &self.g.n[i];
        if n.url.is_empty()
            || n.url == NET
            || (n.kind != Kind::File && src::remote(&n.url).is_some())
        {
            return;
        }
        let u = n.url.clone();
        self.jobs.open(&u);
    }

    /// Back up: close the selection's folder, or select its parent.
    pub fn back(&mut self) {
        let Some(i) = self.sel else { return };
        let n = &self.g.n[i];
        if n.open && n.kids > 0 {
            self.g.close(i);
        } else if n.parent != NONE {
            self.sel = Some(n.parent);
        }
        self.hover = None;
    }

    /// Glide the camera so the whole graph shows, and keep it so while the graph grows
    /// (until the camera is moved by hand).
    pub fn fit(&mut self) {
        self.follow = true;
        let b = self.g.bounds();
        let (bw, bh) = ((b.2 - b.0).max(1.0), (b.3 - b.1).max(1.0));
        // Room for the labels around the edges and the header and hints.
        let (w, h) = (
            (self.view.0 - 80.0).max(1.0),
            (self.view.1 - 160.0).max(1.0),
        );
        let z = (w / bw).min(h / bh).clamp(0.2, 2.5);
        self.glide(((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0 + 10.0 / z), z);
    }

    /// Glide the camera to `c` at zoom `z`; a glide under way keeps its speed.
    pub fn glide(&mut self, c: (f32, f32), z: f32) {
        if self.goal.is_none() {
            let s = |x| Spring { x, v: 0.0 };
            self.springs = [s(self.cam.0), s(self.cam.1), s(self.zoom)];
        }
        self.goal = Some((c, z));
    }

    /// The camera moved by hand: it stops following the graph.
    pub fn hold(&mut self) {
        (self.follow, self.goal) = (false, None);
    }

    /// One frame of motion: the simulation, the camera, the highlight. True while
    /// anything still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = self.g.step(&self.cfg);
        if moving && self.follow {
            self.fit();
        }
        if let Some((c, z)) = self.goal {
            let (o, d) = ink::MOVE;
            let m = self.springs[0].step(c.0, o, d, dt)
                | self.springs[1].step(c.1, o, d, dt)
                | self.springs[2].step(z, o, d, dt);
            (self.cam, self.zoom) = ((self.springs[0].x, self.springs[1].x), self.springs[2].x);
            if !m {
                self.goal = None;
            }
            moving |= m;
        }
        if self.hover.is_some() {
            self.lit = self.hover;
        }
        let (o, d) = ink::FADE;
        moving |= self.glow.step(self.hover.is_some() as u8 as f32, o, d, dt);
        if self.hover.is_none() && self.glow.x == 0.0 {
            self.lit = None;
        }
        moving
    }

    pub fn view(&self, w: f32, h: f32, unit: f32) -> ui::View<'_> {
        ui::View {
            g: &self.g,
            t: &self.theme,
            font: &self.font,
            unit,
            w,
            h,
            cam: self.cam,
            zoom: self.zoom,
            sel: self.sel.filter(|&s| s < self.g.n.len()),
            lit: self.lit.filter(|&s| s < self.g.n.len()),
            glow: self.glow.x,
            button: self.button,
            cfg: &self.cfg,
            panel: self.panel,
            typing: self.typing,
            status: &self.status,
            jobs: &self.jobs,
        }
    }

    pub fn world(&self, (x, y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
        (
            self.cam.0 + (x - w / 2.0) / self.zoom,
            self.cam.1 + (y - h / 2.0) / self.zoom,
        )
    }
}

/// `trellis add <url>` in a terminal: the user name and password go to the keyring.
fn sign_in(url: &str) {
    let t = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
    let exe = std::env::current_exe().unwrap_or_else(|_| "trellis".into());
    let _ = std::process::Command::new(t)
        .args(["--title", "Trellis: sign in", "-e"])
        .arg(exe)
        .args(["add", url])
        .env("TRELLIS_PAUSE", "1")
        .spawn();
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: Pool,
    window: Window,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// The user's layout, for the search field; Shift for Shift+Tab.
    keymap: Option<xkb::State>,
    shift: bool,

    s: State,
    scale: i32,
    size: (i32, i32),
    configured: bool,
    dirty: bool,
    exit: bool,
    shown: bool,
    tick: Instant,

    hits: Vec<(ui::Rect, Hit)>,
    pos: (f32, f32),
    /// Left button: the node held, or the camera being panned, and whether it moved.
    drag: Option<usize>,
    pan: Option<((f32, f32), (f32, f32))>,
    /// A slider being dragged.
    knob: Option<Knob>,
    down: (f32, f32),
    moved: bool,
    last: Option<(usize, Instant)>,
}

pub fn run() -> Res<()> {
    let mut s = State::new()?;
    s.start();
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let window = XdgShell::bind(&globals, &qh)?.create_window(
        compositor.create_surface(&qh),
        WindowDecorations::None,
        &qh,
    );
    window.set_app_id("trellis");
    window.set_title("Trellis");
    window.commit();

    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        compositor,
        shm,
        pool: Pool::default(),
        window,
        pointer: None,
        keyboard: None,
        keymap: None,
        shift: false,
        s,
        scale: 1,
        size: SIZE,
        configured: false,
        dirty: true,
        exit: false,
        shown: true,
        tick: Instant::now(),
        hits: Vec::new(),
        pos: (0.0, 0.0),
        drag: None,
        pan: None,
        knob: None,
        down: (0.0, 0.0),
        moved: false,
        last: None,
    };

    let watch = ink::ThemeWatch::new()?;
    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        app.dirty |= app.s.take();
        if app.shown && app.configured && app.dirty {
            app.draw(&qh);
        }
        app.pool.trim();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let th = {
            let fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            let jobs: Vec<_> = app.s.jobs.fds().collect();
            fds.extend(jobs.iter().map(|f| PollFd::new(f, PollFlags::IN)));
            let now = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let wait = if app.s.jobs.pending() {
                Some(now)
            } else {
                app.pool.wait(None)
            };
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            !fds[1].revents().is_empty()
        };
        if th && watch.fired() {
            app.s.theme = Theme::load();
            app.dirty = true;
        }
        if let Err(e) = guard.read() {
            use smithay_client_toolkit::reexports::client::backend::WaylandError;
            if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock) {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

impl App {
    fn unit(&self) -> f32 {
        ink::a11y::text()
    }

    /// The window in logical pixels of the kit (text size applied).
    fn logical(&self) -> (f32, f32) {
        let k = self.unit();
        (self.size.0 as f32 / k, self.size.1 as f32 / k)
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        // A new window size: fit again if the camera follows the graph.
        let l = self.logical();
        if l != self.s.view {
            self.s.view = l;
            if self.s.follow {
                self.s.fit();
            }
        }
        let moving = self.s.step(dt);
        let s = self.scale.max(1);
        let (w, h) = (self.size.0 * s, self.size.1 * s);
        let mut pool = std::mem::take(&mut self.pool);
        let Ok((buffer, buf)) = pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            self.pool = pool;
            return;
        };
        let (lw, lh) = self.logical();
        let v = self.s.view(lw, lh, s as f32 * self.unit());
        self.hits = ui::paint(
            &mut Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        let surface = self.window.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
            self.shown = false;
        }
        pool.shown(buffer);
        self.pool = pool;
        self.dirty = moving;
    }

    fn node_at(&self, pos: (f32, f32)) -> Option<usize> {
        let w = self.s.world(pos, self.logical());
        let s = &self.s;
        s.g.at(w, 6.0 / s.zoom, |i| s.cfg.shows(&s.g, i))
    }

    fn button_at(&self, (x, y): (f32, f32)) -> Option<Hit> {
        let k = self.unit();
        let (x, y) = (x / k, y / k);
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
            .map(|x| x.1)
    }

    fn press_button(&mut self, h: Hit) {
        let s = &mut self.s;
        s.typing = h == Hit::Search;
        match h {
            Hit::Fit => s.fit(),
            Hit::Scan => s.jobs.find(),
            Hit::Add => sign_in(""),
            Hit::Panel => s.panel ^= true,
            Hit::Sheet | Hit::Search => {}
            Hit::Flag(f) => {
                s.cfg.toggle(f);
                s.cfg.save();
                s.g.heat(0.3);
            }
            Hit::Knob(k) => {
                self.knob = Some(k);
                self.slide();
            }
            Hit::Animate => {
                s.g.replay();
                s.fit();
            }
        }
        self.dirty = true;
    }

    /// The slider held follows the pointer along its track; a force warms the graph.
    fn slide(&mut self) {
        let Some(k) = self.knob else { return };
        let (w, _) = self.logical();
        let x0 = w - 20.0 - ui::PANEL + ui::INSET;
        self.s
            .cfg
            .set(k, (self.pos.0 - x0) / (ui::PANEL - 2.0 * ui::INSET));
        if matches!(k, Knob::Center | Knob::Repel | Knob::Pull | Knob::Dist) {
            self.s.g.heat(0.3);
        }
    }

    /// The pointer at `pos`. Redraws only for a real change: the compositor repeats
    /// motion at a still pointer after each frame, which must not keep frames coming.
    fn motion(&mut self, conn: &Connection, pos: (f32, f32)) {
        let still = pos == self.pos;
        self.pos = pos;
        if (self.knob.is_some() || self.drag.is_some() || self.pan.is_some()) && still {
            return;
        }
        if self.knob.is_some() {
            self.slide();
        } else if let Some(i) = self.drag {
            self.moved |= (pos.0 - self.down.0).hypot(pos.1 - self.down.1) > 4.0;
            if self.moved && i < self.s.g.n.len() {
                self.s.hold();
                let w = self.s.world(pos, self.logical());
                let n = &mut self.s.g.n[i];
                (n.p, n.pin) = (w, true);
                self.s.g.heat(0.3);
            }
        } else if let Some((p0, c0)) = self.pan {
            self.moved |= (pos.0 - p0.0).hypot(pos.1 - p0.1) > 4.0;
            let z = self.s.zoom;
            self.s.cam = (c0.0 - (pos.0 - p0.0) / z, c0.1 - (pos.1 - p0.1) / z);
            if self.moved {
                self.s.hold();
            }
        } else {
            let (b, n) = match self.button_at(pos) {
                Some(b) => (Some(b), None),
                None => (None, self.node_at(pos)),
            };
            if (b, n) != (self.s.button, self.s.hover)
                && let Some(p) = &self.pointer
            {
                let icon = if b.is_some() || n.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                let _ = p.set_cursor(conn, icon);
            }
            if (b, n) == (self.s.button, self.s.hover) {
                return;
            }
            (self.s.button, self.s.hover) = (b, n);
        }
        self.dirty = true;
    }

    fn press(&mut self) {
        if let Some(b) = self.button_at(self.pos) {
            return self.press_button(b);
        }
        self.s.typing = false;
        (self.down, self.moved) = (self.pos, false);
        match self.node_at(self.pos) {
            Some(i) => self.drag = Some(i),
            None => self.pan = Some((self.pos, self.s.cam)),
        }
    }

    fn release(&mut self) {
        if self.knob.take().is_some() {
            self.s.cfg.save();
        } else if let Some(i) = self.drag.take() {
            if let Some(n) = self.s.g.n.get_mut(i) {
                n.pin = false;
            }
            if !self.moved && i < self.s.g.n.len() {
                let double = self
                    .last
                    .is_some_and(|(j, t)| j == i && t.elapsed().as_millis() < 400);
                self.last = Some((i, Instant::now()));
                self.s.activate(i, double);
            }
        } else if self.pan.take().is_some() && !self.moved {
            self.s.sel = None;
        }
        self.dirty = true;
    }

    fn zoom(&mut self, steps: f32) {
        let l = self.logical();
        let before = self.s.world(self.pos, l);
        self.s.hold();
        self.s.zoom = (self.s.zoom * 1.12f32.powf(-steps)).clamp(0.12, 5.0);
        let z = self.s.zoom;
        self.s.cam = (
            before.0 - (self.pos.0 - l.0 / 2.0) / z,
            before.1 - (self.pos.1 - l.1 / 2.0) / z,
        );
        self.dirty = true;
    }

    /// A key while the search field takes them: the user's layout, through xkb.
    fn typed(&mut self, key: u32) {
        let Some(st) = &self.keymap else { return };
        let kc = xkb::Keycode::new(key + 8);
        let q = &mut self.s.cfg.search;
        match st.key_get_one_sym(kc) {
            Keysym::Escape | Keysym::Return | Keysym::KP_Enter | Keysym::Tab => {
                self.s.typing = false
            }
            Keysym::BackSpace => _ = q.pop(),
            _ => {
                let t = st.key_get_utf8(kc);
                if t.chars().all(|c| !c.is_control()) {
                    q.push_str(&t);
                }
            }
        }
        self.s.g.heat(0.1);
        self.dirty = true;
    }

    fn key(&mut self, key: u32) {
        if self.s.typing {
            return self.typed(key);
        }
        let n = self.s.g.n.len();
        match key {
            1 if self.s.panel => self.s.panel = false,
            1 if self.s.sel.is_some() => self.s.sel = None,
            1 => self.exit = true,
            15 => {
                // Tab, Shift+Tab: through the nodes shown.
                let d = if self.shift { n - 1 } else { 1 };
                self.s.sel = Some(self.s.sel.map_or(0, |s| (s + d) % n));
            }
            28 | 57 | 96 => {
                if let Some(i) = self.s.sel {
                    self.s.activate(i, true);
                }
            }
            14 => self.s.back(),        // Backspace
            33 => self.s.fit(),         // F
            13 | 78 => self.zoom(-1.0), // = +
            12 | 74 => self.zoom(1.0),  // - -
            _ => return,
        }
        // Keep the selection in view.
        if let Some(i) = self.s.sel.filter(|&i| i < n) {
            let l = self.logical();
            let p = self.s.view(l.0, l.1, 1.0).screen(self.s.g.n[i].p);
            if p.0 < 0.0 || p.1 < 0.0 || p.0 > l.0 || p.1 > l.1 {
                self.s.hold();
                self.s.glide(self.s.g.n[i].p, self.s.zoom);
            }
        }
        self.dirty = true;
    }
}

/// Render a sample graph to a PPM image, for checking the look and for the docs.
pub fn preview(out: &str) -> Res<()> {
    let mut s = State::new()?;
    let mut g = Graph::new("workstation");
    let home = g.add(0, "Home", "~", Kind::Place, 0);
    let net = g.add(0, "Network", NET, Kind::Net, 0);
    let it = |n: &str, dir: bool, size: u64| src::Item {
        name: n.into(),
        dir,
        size,
    };
    g.fill(
        home,
        [
            "Documents",
            "Pictures",
            "Music",
            "projects",
            "Downloads",
            "Videos",
        ]
        .iter()
        .map(|n| it(n, true, 0))
        .chain([it("notes.md", false, 4_000), it("todo.txt", false, 300)])
        .collect(),
    );
    let fill = |g: &mut Graph, url: &str, names: &[&str]| {
        let i = g.find(url).unwrap();
        let v = names
            .iter()
            .enumerate()
            .map(|(k, n)| it(n, !n.contains('.'), 1000 << (k % 20)))
            .collect();
        g.fill(i, v);
    };
    fill(
        &mut g,
        "~/Pictures",
        &[
            "2026",
            "screens",
            "wallpaper.png",
            "scan.jpg",
            "lake.heic",
            "cat.webp",
        ],
    );
    fill(
        &mut g,
        "~/Pictures/2026",
        &(0..24)
            .map(|k| {
                [
                    "img_01.jpg",
                    "img_02.jpg",
                    "img_03.jpg",
                    "img_04.jpg",
                    "img_05.jpg",
                    "img_06.jpg",
                    "img_07.jpg",
                    "img_08.jpg",
                    "img_09.jpg",
                    "img_10.jpg",
                    "img_11.jpg",
                    "img_12.jpg",
                ][k % 12]
            })
            .collect::<Vec<_>>(),
    );
    fill(
        &mut g,
        "~/projects",
        &["agent-os", "site", "sketch.rs", "README.md"],
    );
    fill(
        &mut g,
        "~/projects/agent-os",
        &[
            "tools",
            "docs",
            "scripts",
            "install.sh",
            "README.md",
            "CLAUDE.md",
            "Cargo.toml",
            "main.rs",
            "lib.rs",
            "ui.rs",
            "graph.rs",
        ],
    );
    fill(
        &mut g,
        "~/Music",
        &["album.flac", "live.flac", "mix.mp3", "demo.ogg", "set.opus"],
    );
    fill(
        &mut g,
        "~/Documents",
        &[
            "taxes",
            "letters",
            "report.pdf",
            "plan.odt",
            "budget.ods",
            "cv.pdf",
            "notes.txt",
        ],
    );
    let nas = g.add(net, "nas · smb", "smb://192.168.1.20/", Kind::Place, 0);
    g.fill(
        nas,
        ["media", "backup", "photos", "public"]
            .iter()
            .map(|n| it(n, true, 0))
            .collect(),
    );
    fill(
        &mut g,
        "smb://192.168.1.20/media",
        &[
            "films",
            "series",
            "trailer.mkv",
            "concert.mp4",
            "clip.webm",
            "intro.mov",
        ],
    );
    g.add(
        net,
        "studio · sftp",
        "sftp://192.168.1.31/~",
        Kind::Place,
        0,
    );
    g.add(
        net,
        "cloud · davs",
        "davs://cloud.example.org/",
        Kind::Place,
        0,
    );
    while g.step(&s.cfg) {}
    s.g = g;
    // TRELLIS_SIZE=WxH: another window shape.
    let (w, h) = std::env::var("TRELLIS_SIZE")
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once('x')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or((1280.0, 800.0));
    s.view = (w, h);
    s.fit();
    while s.step(1.0 / 60.0) {}
    s.hover =
        s.g.find(&std::env::var("TRELLIS_LIT").unwrap_or("~/Pictures".into()));
    s.sel = s.hover;
    for _ in 0..60 {
        s.step(1.0 / 60.0);
    }
    s.status = "3 shares found on the network".into();
    // TRELLIS_PANEL: with the settings panel open.
    s.panel = std::env::var_os("TRELLIS_PANEL").is_some();
    let unit = 2.0;
    let (pw, ph) = ((w * unit) as usize, (h * unit) as usize);
    let mut buf = vec![0u8; pw * ph * 4];
    ui::paint(
        &mut Canvas {
            buf: &mut buf,
            w: pw,
            h: ph,
        },
        &s.view(w, h, unit),
    );
    let mut ppm = format!("P6 {pw} {ph} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        ppm.extend([px[2], px[1], px[0]]);
    }
    Ok(std::fs::write(out, ppm)?)
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        f: i32,
    ) {
        self.scale = f;
        self.dirty = true;
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.shown = true;
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        c: WindowConfigure,
        _: u32,
    ) {
        let d = |v: Option<std::num::NonZeroU32>, d: i32| v.map_or(d, |v| v.get() as i32);
        self.size = (d(c.new_size.0, self.size.0), d(c.new_size.1, self.size.1));
        self.configured = true;
        self.dirty = true;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat
                .get_pointer_with_theme::<_, ()>(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    surface,
                    ThemeSpec::default(),
                )
                .ok();
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, Keys));
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            p.pointer().release();
        }
        if cap == Capability::Keyboard
            && let Some(k) = self.keyboard.take()
        {
            k.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

/// Raw keyboard without xkbcommon: a few fixed keys (evdev codes). Tab walks the
/// nodes, Enter opens, Backspace closes a folder or steps up, F fits, +/- zoom, Esc.
struct Keys;

impl Dispatch2<wl_keyboard::WlKeyboard, App> for Keys {
    fn event(
        &self,
        app: &mut App,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match ev {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                ..
            } => {
                // Every client's fd shares one file offset: read from the start.
                let mut file = File::from(fd);
                let mut s = String::new();
                if file
                    .rewind()
                    .and_then(|_| file.read_to_string(&mut s))
                    .is_ok()
                {
                    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                    app.keymap = xkb::Keymap::new_from_string(
                        &ctx,
                        s.trim_end_matches('\0').to_owned(),
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                    .map(|km| xkb::State::new(&km));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                app.shift = ink::keys::shift(mods_depressed);
                if let Some(st) = &mut app.keymap {
                    st.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            // Back from a sign-in terminal: show a share it saved.
            wl_keyboard::Event::Enter { .. } => app.dirty |= app.s.shares(),
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => app.key(key),
            _ => {}
        }
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            if ev.surface.id() != self.window.wl_surface().id() {
                continue;
            }
            let k = self.unit();
            let pos = (ev.position.0 as f32 / k, ev.position.1 as f32 / k);
            if !matches!(
                ev.kind,
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }
            ) {
                self.pos = pos;
            }
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.motion(conn, pos)
                }
                PointerEventKind::Leave { .. } => {
                    (self.s.hover, self.s.button) = (None, None);
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.release(),
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => {
                    if let Some(i) = self.node_at(self.pos) {
                        self.s.open(i);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.discrete != 0 {
                        vertical.discrete as f32
                    } else {
                        vertical.absolute as f32 / 15.0
                    };
                    if d != 0.0 {
                        self.zoom(d);
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
