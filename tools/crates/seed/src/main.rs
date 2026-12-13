//! `seed`: the Agent OS installer. Full screen in cage on the installer
//! image (iso/): welcome and the machine it found, network, language and
//! keyboard and time zone, disk, account, modules, review, then the install
//! itself (`scripts/install-os`) with live progress.
//!
//! Single-threaded and software-rendered like every Agent OS panel: it
//! redraws only while something moves (a screen sliding in, a switch, the
//! progress bar) and sleeps in poll(2) otherwise.

mod model;
mod ui;

use std::fs::File;
use std::io::{Read, Seek};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use dial::net;
use ink::draw::{Canvas, Rgba};
use ink::{Spring, theme};
use model::{Model, Run, STEPS, Screen};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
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
            BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec,
            ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use ui::{Field, Hit};
use xkbcommon::xkb::{self, Keysym};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: seed [--preview SCREEN FILE.ppm [WxH] | --version]

The Agent OS installer, full screen. It runs on the installer image, as
root: it erases the disk it is given (scripts/install-os does the work).
  --preview   render a screen (welcome, network, region, disk, account,
              modules, review, installing, done, failed) to a PPM image
";

/// The layout is designed for this many units; bigger screens scale it up.
const DESIGN: (f32, f32) = (1280.0, 800.0);
/// How long the install button must be held.
const HOLD: f32 = 1.2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        None => run(),
        Some("--preview") => preview(&args[1..]),
        Some("-V" | "--version") => {
            println!("seed {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(_) => {
            print!("{HELP}");
            Ok(())
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("seed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The kit's typeface (JetBrains Mono) at two weights.
fn fonts() -> Option<(FontVec, FontVec)> {
    const DIR: &str = "/usr/share/fonts/TTF/JetBrainsMono-";
    let a = ink::font(&format!("{DIR}Medium.ttf"))?;
    let b = std::fs::read(format!("{DIR}Bold.ttf"))
        .ok()
        .and_then(|d| FontVec::try_from_vec(d).ok())
        .or_else(|| ink::font(&format!("{DIR}Medium.ttf")))?;
    Some((a, b))
}

/// The backdrop: flat ink on a hairline grid, the screen's corners ticked.
fn backdrop(w: usize, h: usize, k: f32, t: &theme::Theme) -> Vec<u8> {
    let mut buf = vec![0u8; w * h * 4];
    let mut c = Canvas {
        buf: &mut buf,
        w,
        h,
    };
    c.sheet(Rgba::hex(t.dark, 1.0), Rgba::hex(t.dim, 0.5), k);
    let th = k.round().max(1.0);
    c.grid(
        (0.0, 0.0, w as f32, h as f32),
        (48.0 * k).round(),
        th,
        Rgba::hex(t.fg, 0.035),
    );
    buf
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    size: (i32, i32),
    sc: ink::scale::Scale,
    zoom: f32,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// xkb state: the compositor's keymap, or the layout picked on the region screen.
    keys: Option<xkb::State>,
    rate: (u32, u32),
    held: Option<(xkb::Keycode, Instant)>,

    m: Model,
    theme: theme::Theme,
    font: FontVec,
    bold: FontVec,
    bg: Option<(usize, usize, Vec<u8>)>,

    screen: Screen,
    /// Screen change: 0 just changed, 1 settled; and which way it slid.
    trans: Spring,
    dir: f32,
    marker: Spring,
    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    hov: Spring,
    pos: (f32, f32),
    pressed: Option<Hit>,
    focus: Option<Field>,
    born: Instant,
    tick: Instant,

    tab: usize,
    query: [String; 3],
    top: usize,
    rows: usize,
    items: Vec<usize>,
    kbtest: String,

    net: net::State,
    online: Option<String>,
    jobs: dial::Jobs,
    net_at: Instant,
    wifi: Option<usize>,
    wifi_pass: String,
    note: String,

    show_pass: bool,
    knobs: Vec<Spring>,
    hold: f32,
    holding: bool,
    progress: Spring,
    started: Option<Instant>,
    details: bool,
    log: Vec<String>,
    log_at: Instant,

    configured: bool,
    dirty: bool,
    exit: bool,
}

fn run() -> Res<()> {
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
    let sc = ink::scale::Scaler::bind(&globals, &qh).surface(window.wl_surface(), &qh);
    window.set_app_id("seed");
    window.set_title("Install Agent OS");
    window.set_fullscreen(None);
    window.commit();
    let (font, bold) = fonts().ok_or("no font found")?;
    let m = Model::load();
    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new(1920 * 1080 * 4, &shm)?,
        compositor,
        shm,
        window,
        size: (1280, 800),
        sc,
        zoom: 1.0,
        pointer: None,
        keyboard: None,
        keys: None,
        rate: (25, 600),
        held: None,
        knobs: vec![Spring::default(); m.modules.len() + 1],
        m,
        theme: theme::Theme::load(),
        font,
        bold,
        bg: None,
        screen: Screen::Welcome,
        trans: Spring { x: 0.0, v: 0.0 },
        dir: 1.0,
        marker: Spring::default(),
        hits: Vec::new(),
        hover: None,
        hov: Spring::default(),
        pos: (0.0, 0.0),
        pressed: None,
        focus: None,
        born: Instant::now(),
        tick: Instant::now(),
        tab: 0,
        query: Default::default(),
        top: 0,
        rows: 1,
        items: Vec::new(),
        kbtest: String::new(),
        net: net::State::default(),
        online: None,
        jobs: dial::Jobs::default(),
        net_at: Instant::now() - Duration::from_secs(60),
        wifi: None,
        wifi_pass: String::new(),
        note: String::new(),
        show_pass: false,
        hold: 0.0,
        holding: false,
        progress: Spring::default(),
        started: None,
        details: false,
        log: Vec::new(),
        log_at: Instant::now(),
        configured: false,
        dirty: true,
        exit: false,
    };
    app.knobs[app.m.modules.len()].x = app.m.snapshots as u8 as f32;
    app.refilter();
    net::rescan(&mut app.jobs);
    app.poll_net();

    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        let moving = app.step();
        if app.dirty {
            app.draw();
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        // Frames while something moves (fewer while installing: the build
        // needs the CPU), the caret's blink, key repeat, network checks.
        let mut wait: Option<Duration> = if moving {
            Some(Duration::from_millis(
                if app.screen == Screen::Installing && app.trans.x > 0.99 {
                    80
                } else {
                    12
                },
            ))
        } else if app.focus.is_some() {
            Some(Duration::from_millis(530))
        } else if app.screen == Screen::Network || app.jobs.busy() {
            Some(Duration::from_millis(700))
        } else {
            None
        };
        if let Some((_, at)) = app.held {
            let r = at.saturating_duration_since(Instant::now());
            wait = Some(wait.map_or(r, |w| w.min(r)));
        }
        let wl = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            let ts = wait.map(|w| Timespec {
                tv_sec: w.as_secs() as _,
                tv_nsec: w.subsec_nanos() as _,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            !fds[0].revents().is_empty()
        };
        if wl {
            if let Err(e) = guard.read() {
                use smithay_client_toolkit::reexports::client::backend::WaylandError;
                if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock)
                {
                    return Err(e.into());
                }
            }
        } else {
            drop(guard);
        }
        if let Some((kc, at)) = app.held
            && at <= Instant::now()
        {
            app.held = Some((
                kc,
                at + Duration::from_millis(1000 / app.rate.0.max(1) as u64),
            ));
            app.key(kc);
        }
        // The caret blinks.
        if app.focus.is_some() {
            app.dirty = true;
        }
        let (done, err) = app.jobs.reap();
        if let Some(e) = err {
            app.note = e;
        }
        if done || (app.screen == Screen::Network && app.net_at.elapsed() > Duration::from_secs(2))
        {
            app.poll_net();
        }
    }
    Ok(())
}

impl App {
    /// Advance every animation by the time since the last frame. True while
    /// anything still moves.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        let mut m = false;
        m |= self.trans.step(1.0, 11.0, 0.92, dt);
        let cur = STEPS
            .iter()
            .position(|s| *s == self.screen)
            .unwrap_or(STEPS.len() - 1);
        let (o, z) = ink::MOVE;
        m |= self.marker.step(cur as f32, o * 0.7, z, dt);
        let (o, z) = ink::FADE;
        m |= self
            .hov
            .step(self.hover.is_some() as u8 as f32, o * 0.6, z, dt);
        for (i, k) in self.knobs.iter_mut().enumerate() {
            let on = self.m.modules.get(i).map_or(self.m.snapshots, |x| x.on);
            m |= k.step(on as u8 as f32, 22.0, 0.7, dt);
        }
        if self.holding {
            self.hold += dt / HOLD;
            if self.hold >= 1.0 {
                self.holding = false;
                self.hold = 0.0;
                self.install();
            }
            m = true;
        } else if self.hold > 0.0 {
            self.hold = (self.hold - dt * 3.0).max(0.0);
            m = true;
        }
        if self.m.pump() {
            if matches!(self.m.run, Run::Done | Run::Failed(_)) {
                self.log = Model::log_tail(60);
                self.go(Screen::Done);
            }
            self.dirty = true;
        }
        if self.screen == Screen::Installing {
            let p = match self.m.run {
                Run::Going(p, _) => p as f32,
                _ => 100.0,
            };
            self.progress.step(p, 3.0, 1.0, dt);
            if self.details && self.log_at.elapsed() > Duration::from_millis(700) {
                self.log = Model::log_tail(40);
                self.log_at = Instant::now();
            }
            m = true;
        }
        // The check on the last screen draws itself in.
        if self.screen == Screen::Done && self.since() < 1.0 {
            m = true;
        }
        self.dirty |= m;
        m
    }

    fn since(&self) -> f32 {
        self.born.elapsed().as_secs_f32()
    }

    fn poll_net(&mut self) {
        self.net_at = Instant::now();
        self.net = net::state();
        let full = Command::new("nmcli")
            .args(["networking", "connectivity"])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "full");
        self.online = full.then(|| {
            if let Some(w) = &self.net.wired {
                format!("by cable ({w})")
            } else if let Some(n) = self.net.nets.iter().find(|n| n.active) {
                format!("to {}", n.ssid)
            } else {
                String::new()
            }
        });
        if self.online.is_some() {
            self.note.clear();
        }
        self.dirty = true;
    }

    /// Show `s`, sliding in from the side it comes from.
    fn go(&mut self, s: Screen) {
        let idx = |s: Screen| STEPS.iter().position(|x| *x == s).unwrap_or(STEPS.len());
        self.dir = if idx(s) >= idx(self.screen) {
            1.0
        } else {
            -1.0
        };
        self.screen = s;
        self.trans = Spring { x: 0.0, v: 0.0 };
        self.hover = None;
        self.born = Instant::now();
        self.focus = match s {
            Screen::Region => Some(Field::Search),
            Screen::Account => Some(Field::User),
            _ => None,
        };
        if s == Screen::Network {
            self.poll_net();
        }
        self.dirty = true;
    }

    fn next(&mut self) {
        let s = match self.screen {
            // Online already (a cable): no need to ask.
            Screen::Welcome if self.online.is_some() => Screen::Region,
            Screen::Welcome => Screen::Network,
            Screen::Network if self.online.is_some() => Screen::Region,
            Screen::Region => Screen::Disk,
            Screen::Disk if self.m.disk.is_some() => Screen::Account,
            Screen::Account if self.m.account_problem().is_none() => Screen::Modules,
            Screen::Modules => Screen::Review,
            _ => return,
        };
        self.go(s);
    }

    fn back(&mut self) {
        let s = match self.screen {
            Screen::Network => Screen::Welcome,
            Screen::Region if self.online.is_some() => Screen::Welcome,
            Screen::Region => Screen::Network,
            Screen::Disk => Screen::Region,
            Screen::Account => Screen::Disk,
            Screen::Modules => Screen::Account,
            Screen::Review => Screen::Modules,
            _ => return,
        };
        self.go(s);
    }

    fn install(&mut self) {
        self.m.start();
        self.started = Some(Instant::now());
        self.progress = Spring::default();
        self.go(Screen::Installing);
        if let Run::Failed(_) = self.m.run {
            self.log = Model::log_tail(60);
            self.go(Screen::Done);
        }
    }

    fn list(&self) -> &[model::Item] {
        match self.tab {
            0 => &self.m.locales,
            1 => &self.m.layouts,
            _ => &self.m.zones,
        }
    }

    /// Filter the open list by the search, and show the pick.
    fn refilter(&mut self) {
        self.items = model::filter(self.list(), &self.query[self.tab]);
        let at = self.items.iter().position(|&i| i == self.m.pick[self.tab]);
        self.top = match at {
            Some(a) if self.query[self.tab].is_empty() => a.saturating_sub(self.rows / 2),
            _ => 0,
        };
        self.dirty = true;
    }

    fn pick(&mut self, i: usize) {
        self.m.pick[self.tab] = i;
        if self.tab == 1 {
            self.set_layout();
        }
        self.dirty = true;
    }

    /// Type with the picked layout from now on (cage keeps its own).
    fn set_layout(&mut self) {
        let id = &self.m.layouts[self.m.pick[1]].id;
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        if let Some(km) =
            xkb::Keymap::new_from_names(&ctx, "", "", id, "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)
        {
            self.keys = Some(xkb::State::new(&km));
        }
    }

    fn field(&mut self, f: Field) -> Option<&mut String> {
        Some(match f {
            Field::User => &mut self.m.user,
            Field::Host => &mut self.m.host,
            Field::Pass => &mut self.m.pass,
            Field::Pass2 => &mut self.m.pass2,
            Field::Search => &mut self.query[self.tab],
            Field::KbTest => &mut self.kbtest,
            Field::WifiPass => &mut self.wifi_pass,
        })
    }

    /// Text typed into the focused field (`None` = backspace, `Some("")` = clear).
    fn edit(&mut self, s: Option<&str>) {
        let Some(f) = self.focus else {
            return;
        };
        if f == Field::User {
            let mut u = self.m.user.clone();
            match s {
                Some("") => u.clear(),
                Some(s) => u.push_str(&s.to_lowercase()),
                None => {
                    u.pop();
                }
            }
            self.m.set_user(u);
        } else if let Some(v) = self.field(f) {
            match s {
                Some("") => v.clear(),
                Some(s) => v.push_str(s),
                None => {
                    v.pop();
                }
            }
            match f {
                Field::Host => {
                    self.m.host_auto = false;
                    self.m.host = self.m.host.to_lowercase();
                }
                Field::Search => self.refilter(),
                _ => {}
            }
        }
        self.dirty = true;
    }

    fn focus_cycle(&mut self, back: bool) {
        let order: &[Field] = match self.screen {
            Screen::Account => &[Field::User, Field::Host, Field::Pass, Field::Pass2],
            _ => return,
        };
        let i = self
            .focus
            .and_then(|f| order.iter().position(|x| *x == f))
            .unwrap_or(0);
        let n = order.len();
        self.focus = Some(order[if back { (i + n - 1) % n } else { (i + 1) % n }]);
        self.dirty = true;
    }

    fn set_tab(&mut self, t: usize) {
        self.tab = t;
        self.focus = Some(Field::Search);
        self.refilter();
    }

    fn key(&mut self, kc: xkb::Keycode) {
        let Some(st) = &self.keys else {
            return;
        };
        let sym = st.key_get_one_sym(kc);
        let ctrl = st.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE);
        let text = st.key_get_utf8(kc);
        self.dirty = true;
        if self.screen == Screen::Installing {
            if sym == Keysym::d && ctrl {
                self.details = !self.details;
            }
            return;
        }
        match sym {
            Keysym::Escape => self.back(),
            Keysym::Return | Keysym::KP_Enter => match (self.screen, self.focus) {
                (Screen::Network, Some(Field::WifiPass)) => self.join(),
                (Screen::Done, _) => {}
                _ => self.next(),
            },
            Keysym::Tab | Keysym::ISO_Left_Tab if self.screen == Screen::Region => {
                let back = sym == Keysym::ISO_Left_Tab;
                self.set_tab((self.tab + if back { 2 } else { 1 }) % 3);
            }
            Keysym::Tab | Keysym::ISO_Left_Tab => self.focus_cycle(sym == Keysym::ISO_Left_Tab),
            Keysym::Up | Keysym::Down if self.screen == Screen::Region => {
                let at = self.items.iter().position(|&i| i == self.m.pick[self.tab]);
                let n = self.items.len();
                if n > 0 {
                    let to = match (at, sym == Keysym::Down) {
                        (None, _) => 0,
                        (Some(a), true) => (a + 1).min(n - 1),
                        (Some(a), false) => a.saturating_sub(1),
                    };
                    self.pick(self.items[to]);
                    if to < self.top {
                        self.top = to;
                    } else if to >= self.top + self.rows {
                        self.top = to + 1 - self.rows;
                    }
                }
            }
            Keysym::Up | Keysym::Down if self.screen == Screen::Disk => {
                let ok: Vec<usize> = (0..self.m.disks.len())
                    .filter(|&i| self.m.disk_ok(i))
                    .collect();
                if !ok.is_empty() {
                    let at = self.m.disk.and_then(|d| ok.iter().position(|&x| x == d));
                    let to = match (at, sym == Keysym::Down) {
                        (None, _) => 0,
                        (Some(a), true) => (a + 1).min(ok.len() - 1),
                        (Some(a), false) => a.saturating_sub(1),
                    };
                    self.m.disk = Some(ok[to]);
                }
            }
            Keysym::BackSpace => self.edit(None),
            Keysym::u if ctrl => self.edit(Some("")),
            _ if !ctrl && !text.is_empty() && !text.chars().any(char::is_control) => {
                self.edit(Some(&text))
            }
            _ => {}
        }
    }

    fn join(&mut self) {
        let Some(n) = self.wifi.and_then(|i| self.net.nets.get(i)) else {
            return;
        };
        let mut c = Command::new("nmcli");
        c.args(["device", "wifi", "connect", &n.ssid]);
        if n.secure && !n.known {
            if self.wifi_pass.is_empty() {
                self.focus = Some(Field::WifiPass);
                return;
            }
            c.args(["password", &self.wifi_pass]);
        }
        self.note = format!("Joining {}…", n.ssid);
        if let Err(e) = self.jobs.run(&mut c) {
            self.note = e;
        }
        self.dirty = true;
    }

    fn press(&mut self) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            if self.screen != Screen::Region {
                self.focus = None;
            }
            return;
        };
        self.dirty = true;
        match h {
            Hit::Next => self.next(),
            Hit::Back => self.back(),
            Hit::Shell => self.exit = true,
            Hit::Field(f) => self.focus = Some(f),
            Hit::ShowPass => self.show_pass = !self.show_pass,
            Hit::Wifi(i) => {
                self.wifi = Some(i);
                self.wifi_pass.clear();
                let n = &self.net.nets[i];
                if n.active {
                } else if n.secure && !n.known {
                    self.focus = Some(Field::WifiPass);
                } else {
                    self.join();
                }
            }
            Hit::Join => self.join(),
            Hit::Rescan => net::rescan(&mut self.jobs),
            Hit::Tab(t) => self.set_tab(t),
            Hit::Pick(i) => self.pick(i),
            Hit::Disk(i) => self.m.disk = Some(i),
            Hit::Module(i) => self.m.modules[i].on ^= true,
            Hit::Snapshots => self.m.snapshots ^= true,
            Hit::Change(s) => {
                if s == Screen::Region {
                    self.tab = 0;
                    self.refilter();
                }
                self.go(s);
            }
            Hit::Install => {
                self.holding = true;
                self.pressed = Some(h);
            }
            Hit::Details => {
                self.details ^= true;
                self.log = Model::log_tail(40);
            }
            Hit::Restart => {
                let _ = Command::new("systemctl").arg("reboot").status();
            }
            Hit::Retry => {
                self.m.run = Run::Idle;
                self.go(Screen::Review);
            }
        }
    }

    fn release(&mut self) {
        if self.pressed.take() == Some(Hit::Install) {
            self.holding = false;
        }
    }

    fn motion(&mut self, conn: &Connection) {
        let h = ui::hit(&self.hits, self.pos.0, self.pos.1);
        if h != self.hover {
            self.hover = h;
            self.hov = Spring::default();
            self.dirty = true;
            if let Some(p) = &self.pointer {
                let icon = match h {
                    Some(Hit::Field(_)) => CursorIcon::Text,
                    Some(_) => CursorIcon::Pointer,
                    None => CursorIcon::Default,
                };
                let _ = p.set_cursor(conn, icon);
            }
            if self.pressed == Some(Hit::Install) && h != Some(Hit::Install) {
                self.release();
            }
        }
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let s = self.sc.get();
        let (w, h) = self.sc.px(self.size.0, self.size.1);
        let time = self.since();
        let caret = self.born.elapsed().as_millis() % 1060 < 530;
        let knobs: Vec<f32> = self.knobs.iter().map(|k| k.x).collect();
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("seed: could not allocate a {w}x{h} buffer");
            return;
        };
        let (wu, hu) = (w as usize, h as usize);
        self.zoom = (self.size.0 as f32 / DESIGN.0)
            .min(self.size.1 as f32 / DESIGN.1)
            .clamp(0.7, 3.0);
        let k = s * self.zoom;
        let log = std::mem::take(&mut self.log);
        let out = frame(
            buf,
            (wu, hu),
            &mut self.bg,
            &ui::View {
                m: &self.m,
                t: &self.theme,
                font: &self.font,
                bold: &self.bold,
                k,
                w: w as f32 / k,
                h: h as f32 / k,
                screen: self.screen,
                marker: self.marker.x,
                time,
                hover: self.hover,
                hov: self.hov.x,
                focus: self.focus,
                caret,
                tab: self.tab,
                query: &self.query[self.tab],
                items: &self.items,
                top: self.top,
                net: &self.net,
                online: self.online.as_deref(),
                wifi: self.wifi,
                wifi_pass: &self.wifi_pass,
                note: &self.note,
                show_pass: self.show_pass,
                kbtest: &self.kbtest,
                knobs: &knobs,
                hold: self.hold,
                progress: self.progress.x.clamp(0.0, 100.0),
                elapsed: self.started.map_or(0, |s| s.elapsed().as_secs()),
                details: self.details,
                log: &log,
            },
            self.trans.x,
            self.dir,
        );
        self.log = log;
        self.hits = out.hits;
        self.rows = out.rows.max(1);
        self.dirty = false;
        let surface = self.window.wl_surface();
        self.sc.set(surface, self.size.0, self.size.1);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
    }
}

/// One frame into `buf`: the backdrop, then the screen sliding and fading in
/// (`t` 0 to 1). Hits come back in layout units.
fn frame(
    buf: &mut [u8],
    (w, h): (usize, usize),
    bg: &mut Option<(usize, usize, Vec<u8>)>,
    v: &ui::View,
    t: f32,
    dir: f32,
) -> ui::Out {
    if bg.as_ref().is_none_or(|b| (b.0, b.1) != (w, h)) {
        *bg = Some((w, h, backdrop(w, h, v.k, v.t)));
    }
    let back = &bg.as_ref().expect("backdrop").2;
    buf.copy_from_slice(back);
    let t = t.clamp(0.0, 1.0);
    // Paint the screen shifted toward where it comes from, then lay the
    // backdrop back over it by what is left of the fade.
    let shift = (1.0 - t) * 56.0 * dir;
    let mut c = Canvas { buf, w, h };
    let out = ui::paint(&mut c, v, shift);
    if t < 0.999 {
        let a = ((1.0 - t) * 255.0) as u32;
        // Below the header only: the step marks glide on their own.
        let from = ((72.0 * v.k) as usize).min(h) * w * 4;
        for (d, s) in buf[from..].iter_mut().zip(&back[from..]) {
            *d = ((*d as u32 * (255 - a) + *s as u32 * a) / 255) as u8;
        }
    }
    out
}

/// A screen rendered with sample answers, for checking the look without a
/// display or an install (`--preview`).
fn preview(args: &[String]) -> Res<()> {
    let name = args.first().map_or("welcome", String::as_str);
    let out = args.get(1).map_or("seed.ppm", String::as_str);
    let (w, h) = args
        .get(2)
        .and_then(|s| s.split_once('x'))
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .unwrap_or((2560usize, 1600usize));
    let mut m = Model::sample();
    let screen = match name {
        "network" => Screen::Network,
        "region" => Screen::Region,
        "disk" => Screen::Disk,
        "account" => Screen::Account,
        "modules" => Screen::Modules,
        "review" => Screen::Review,
        "installing" => {
            m.run = Run::Going(62, "Building the desktop tools for this machine".into());
            Screen::Installing
        }
        "done" => Screen::Done,
        "failed" => {
            m.run = Run::Failed("install.sh did not finish".into());
            Screen::Done
        }
        _ => Screen::Welcome,
    };
    let (font, bold) = fonts().ok_or("no font found")?;
    let t = theme::Theme::load();
    let k = (w as f32 / DESIGN.0).min(h as f32 / DESIGN.1);
    let tab = if screen == Screen::Region { 2 } else { 0 };
    let items = model::filter(&m.zones, "america");
    let knobs: Vec<f32> = m
        .modules
        .iter()
        .map(|x| x.on as u8 as f32)
        .chain([m.snapshots as u8 as f32])
        .collect();
    let netst = net::State {
        wifi: Some(true),
        wired: None,
        nets: [
            ("Studio", 82, true, true, true),
            ("Studio 5G", 74, true, false, true),
            ("Cafe", 51, false, false, false),
            ("Upstairs", 33, true, false, false),
        ]
        .iter()
        .map(|n| net::Net {
            ssid: n.0.into(),
            signal: n.1,
            secure: n.2,
            active: n.3,
            known: n.4,
        })
        .collect(),
    };
    let log: Vec<String> = [
        "== Installing Agent OS",
        " ok   layers: gpu-nvidia cpu-intel (host atlas)",
        " ok   packages and services",
        " ok   ~/.config/hypr/hyprland.lua",
        "   Compiling ink v0.1.0",
        "   Compiling rail v0.1.0",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let v = ui::View {
        m: &m,
        t: &t,
        font: &font,
        bold: &bold,
        k,
        w: w as f32 / k,
        h: h as f32 / k,
        screen,
        marker: STEPS.iter().position(|s| *s == screen).unwrap_or(0) as f32,
        time: 3.2,
        hover: None,
        hov: 0.0,
        focus: match screen {
            Screen::Account => Some(Field::Pass2),
            Screen::Region => Some(Field::Search),
            _ => None,
        },
        caret: true,
        tab,
        query: if tab == 2 { "america" } else { "" },
        items: &items,
        top: 0,
        net: &netst,
        online: Some("to Studio"),
        wifi: None,
        wifi_pass: "",
        note: "",
        show_pass: false,
        kbtest: "",
        knobs: &knobs,
        hold: if screen == Screen::Review { 0.45 } else { 0.0 },
        progress: 62.0,
        elapsed: 9 * 60 + 12,
        details: false,
        log: &log,
    };
    let mut buf = vec![0u8; w * h * 4];
    let mut bg = None;
    frame(&mut buf, (w, h), &mut bg, &v, 1.0, 1.0);
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        ppm.extend([px[2], px[1], px[0]]);
    }
    Ok(std::fs::write(out, ppm)?)
}

impl ink::scale::Scaled for App {
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {
        self.dirty = true;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        f: i32,
    ) {
        self.sc.whole(f);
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
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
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
        // Never in the middle of an install.
        self.exit = self.screen != Screen::Installing;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        c: WindowConfigure,
        _: u32,
    ) {
        if let (Some(w), Some(h)) = c.new_size {
            self.size = (w.get() as i32, h.get() as i32);
        }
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

/// The keyboard through xkbcommon: the compositor's layout until one is picked.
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
        use wl_keyboard::{Event, KeyState, KeymapFormat};
        match ev {
            Event::Keymap {
                format: WEnum::Value(KeymapFormat::XkbV1),
                fd,
                ..
            } => {
                let mut file = File::from(fd);
                let mut s = String::new();
                if file
                    .rewind()
                    .and_then(|_| file.read_to_string(&mut s))
                    .is_err()
                {
                    return;
                }
                let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                let s = s.trim_end_matches('\0').to_owned();
                if let Some(km) = xkb::Keymap::new_from_string(
                    &ctx,
                    s,
                    xkb::KEYMAP_FORMAT_TEXT_V1,
                    xkb::KEYMAP_COMPILE_NO_FLAGS,
                ) {
                    app.keys = Some(xkb::State::new(&km));
                }
                if app.m.pick[1] != app.m.layouts.iter().position(|l| l.id == "us").unwrap_or(0) {
                    app.set_layout();
                }
            }
            Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(st) = &mut app.keys {
                    st.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            Event::RepeatInfo { rate, delay } => {
                app.rate = (rate.max(0) as u32, delay.max(0) as u32)
            }
            Event::Key { key, state, .. } => {
                let kc = xkb::Keycode::new(key + 8);
                if state == WEnum::Value(KeyState::Pressed) {
                    let repeats = app.rate.0 > 0
                        && app
                            .keys
                            .as_ref()
                            .is_some_and(|s| s.get_keymap().key_repeats(kc));
                    app.held = repeats.then(|| {
                        (
                            kc,
                            Instant::now() + Duration::from_millis(app.rate.1 as u64),
                        )
                    });
                    app.key(kc);
                } else if app.held.is_some_and(|h| h.0 == kc) {
                    app.held = None;
                }
            }
            Event::Leave { .. } => app.held = None,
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
            self.pos = (
                ev.position.0 as f32 / self.zoom,
                ev.position.1 as f32 / self.zoom,
            );
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.motion(conn)
                }
                PointerEventKind::Leave { .. } => {
                    self.hover = None;
                    self.release();
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.release(),
                PointerEventKind::Axis { vertical, .. }
                    if vertical.absolute != 0.0 && self.screen == Screen::Region =>
                {
                    let max = self.items.len().saturating_sub(self.rows);
                    let d = if vertical.absolute > 0.0 { 3 } else { -3isize };
                    let to = (self.top as isize + d).clamp(0, max as isize) as usize;
                    if to != self.top {
                        self.top = to;
                        self.dirty = true;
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
