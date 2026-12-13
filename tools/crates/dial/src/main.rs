//! `dial`: Agent OS Dial. Display, sound, network, theme and modules
//! in one window, instead of editing config files.
//!
//! Single-threaded: it blocks in poll(2) on the Wayland socket, the sound
//! server, `nmcli monitor` and the Agent OS state folder, and reads each
//! section's state again only when one of them reports a change. Closed
//! with Esc; nothing of it runs while it is closed.

use ink::draw;
use ink::theme;
mod ui;

use std::io::Read;
use std::process::{Child, ExitCode};
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use dial::{display, host, net, themes};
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
    shm::{Shm, ShmHandler},
};

use ui::{Hit, Sec};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: dial [SECTION | welcome | --preview SECTION FILE.ppm [welcome] | --version]

Agent OS Dial: display, sound, network, power, theme, accessibility, session,
backups, updates, companion, agent and modules. Esc closes it; Tab and Enter reach
every control.
  SECTION          open at display, sound, network, power, theme, accessibility,
                   session, backups, updates, companion, agent or modules
  welcome          the first-run setup: network, agent, modules, theme, companion
                   and backups, one step at a time (module welcome)
  --preview        render a section to a PPM image (no Wayland needed); with
                   welcome, as a step of the first-run setup
";

/// The most a big window enlarges text and controls.
const MAX_ZOOM: f32 = 1.5;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn section(s: &str) -> Option<Sec> {
    ui::SECS
        .into_iter()
        .find(|x| format!("{x:?}").eq_ignore_ascii_case(s))
}

fn main() -> ExitCode {
    ink::log_panics("dial");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(Sec::Display, false),
        Some("welcome") => run(ui::STEPS[0], true),
        Some("--preview") => {
            let s = args
                .next()
                .and_then(|s| section(&s))
                .unwrap_or(Sec::Display);
            let out = args.next().unwrap_or_else(|| "dial.ppm".into());
            preview(s, &out, args.next().as_deref() == Some("welcome"))
        }
        Some("-V" | "--version") => {
            println!("dial {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(s) if let Some(sec) = section(s) => run(sec, false),
        Some(_) => {
            print!("{HELP}");
            Ok(())
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("dial: {e}");
            ExitCode::FAILURE
        }
    }
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: ink::shm::Pool,
    window: Window,
    tile: Option<(i32, i32)>,
    zoom: f32,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Shift held (Shift+Tab steps back).
    shift: bool,

    st: dial::State,
    sec: Sec,
    /// The first-run setup, not Dial.
    welcome: bool,
    scroll: f32,
    /// The open section's height and the window's, in layout units.
    need: f32,
    view_h: f32,
    status: String,

    theme: theme::Theme,
    font: FontVec,
    sc: ink::scale::Scale,
    configured: bool,
    dirty: bool,
    exit: bool,
    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    /// The screen reader's view (module a11y, screen reader on).
    reader: Option<ink::reader::Reader>,
    pos: (f32, f32),
    /// The slider held, its rectangle, and when it last sent a value.
    drag: Option<(ui::Slide, ui::Rect)>,
    sent: Instant,
}

fn run(sec: Sec, welcome: bool) -> Res<()> {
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
    window.set_app_id("dial");
    window.set_title(if welcome { "Welcome" } else { "Dial" });
    window.commit();

    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: Default::default(),
        compositor,
        shm,
        window,
        tile: None,
        zoom: 1.0,
        pointer: None,
        keyboard: None,
        shift: false,
        st: dial::State::load("dial"),
        sec,
        welcome,
        scroll: 0.0,
        need: 0.0,
        view_h: 0.0,
        status: String::new(),
        theme: theme::Theme::load(),
        font: ink::font("").ok_or("no font found")?,
        sc,
        configured: false,
        dirty: true,
        exit: false,
        hits: Vec::new(),
        hover: None,
        reader: ink::reader::Reader::new("Dial"),
        pos: (0.0, 0.0),
        drag: None,
        sent: Instant::now(),
    };
    net::rescan(&mut app.st.jobs);
    // A line from `nmcli monitor` on every network change.
    let mut nm: Option<Child> = net::monitor();

    let watch = ink::ThemeWatch::new()?;
    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        if app.dirty {
            app.draw();
        }
        app.pool.trim();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let r = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            let snd = app.st.sound.as_ref().map(|s| {
                fds.push(PollFd::new(s.fd(), PollFlags::IN));
                fds.len() - 1
            });
            let net = nm.as_ref().and_then(|c| c.stdout.as_ref()).map(|o| {
                fds.push(PollFd::new(o, PollFlags::IN));
                fds.len() - 1
            });
            let rd = app.reader.as_ref().map(|r| {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
                fds.len() - 1
            });
            // While a command runs, wake to reap it; otherwise sleep (or free
            // the drawing memory once the window is still).
            let wait = app
                .pool
                .wait(app.st.jobs.busy().then_some(Duration::from_millis(150)));
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let on = |i: Option<usize>| i.is_some_and(|i| !fds[i].revents().is_empty());
            [on(Some(0)), on(Some(1)), on(snd), on(net), on(rd)]
        };
        if r[4] {
            app.ask();
        }
        if r[1] && watch.fired() {
            app.theme = theme::Theme::load();
            app.st.agent_os();
            ink::reader::sync(&mut app.reader, "Dial");
            app.dirty = true;
            // The setup was finished elsewhere (the companion app).
            app.exit |= app.welcome && dial::welcome::done().exists();
        }
        if r[0] {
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
        if r[2]
            && let Some(s) = &mut app.st.sound
        {
            match s.pump() {
                Some(ch) => app.dirty |= ch,
                None => (app.st.sound, app.dirty) = (None, true),
            }
        }
        let mut net_changed = false;
        if r[3]
            && let Some(o) = nm.as_mut().and_then(|c| c.stdout.as_mut())
        {
            let mut b = [0; 4096];
            match o.read(&mut b) {
                Ok(1..) => net_changed = true,
                _ => nm = None,
            }
        }
        let (done, err) = app.st.reap();
        if let Some(e) = err {
            app.status = e;
        }
        if net_changed {
            app.st.net = net::state();
        }
        app.dirty |= net_changed || done;
    }
    if let Some(mut c) = nm {
        let _ = c.kill();
        let _ = c.wait();
    }
    Ok(())
}

impl App {
    fn press(&mut self) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        self.dirty = true;
        self.status.clear();
        let r = match h {
            Hit::Slide(s) => {
                self.drag = self.hits.iter().find(|x| x.1 == h).map(|x| (s, x.0));
                self.slide(true);
                Ok(())
            }
            Hit::Tab(s) if s != self.sec => {
                (self.sec, self.scroll) = (s, 0.0);
                match s {
                    Sec::Display => self.st.mons = display::monitors(),
                    Sec::Network => net::rescan(&mut self.st.jobs),
                    Sec::Companion => self.st.devices = dial::companion::list(),
                    // An install may have finished since (the setup's backup step).
                    Sec::Backups => self.st.agent_os(),
                    _ => {}
                }
                Ok(())
            }
            Hit::Tab(_) => Ok(()),
            Hit::Do(a) => self.st.act(a),
        };
        self.exit |= r.is_ok() && matches!(h, Hit::Do(dial::Act::Finish(_)));
        if let Err(e) = r {
            self.status = e;
        }
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let s = self.sc.get();
        let (tw, th) = self.tile.unwrap_or((ui::W as i32, 560));
        // Larger text (accessibility) lets it grow further, as far as the tile is wide.
        self.zoom = (tw as f32 / ui::W).clamp(0.5, MAX_ZOOM * ink::a11y::text());
        let (lw, lh) = (tw as f32 / self.zoom, th as f32 / self.zoom);
        self.scroll = self.scroll.min((self.need - lh).max(0.0)).max(0.0);
        let (w, h) = self.sc.px(tw, th);
        let Ok((buffer, buf)) = self.pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            eprintln!("dial: could not allocate a {w}x{h} buffer");
            return;
        };
        let st = &self.st;
        let v = ui::View {
            t: &self.theme,
            font: &self.font,
            scale: s * self.zoom,
            w: lw,
            h: lh,
            hover: self.hover,
            sec: self.sec,
            scroll: self.scroll,
            mons: &st.mons,
            sound: st
                .sound
                .as_ref()
                .map(|s| [s.choices(dial::sound::OUT), s.choices(dial::sound::MIC)]),
            net: &st.net,
            busy: self.st.jobs.busy(),
            themes: &st.themes,
            current: &st.current,
            auto: st.auto,
            wall: st.wall,
            agents: &st.agents,
            agent: &st.agent,
            welcome: self.welcome,
            picks: &st.picks,
            picked: st.picked(),
            catalog: &st.catalog,
            on: &st.on,
            applied: &st.applied,
            hw: &st.hw,
            pending: st.pending(),
            session: st.session,
            cards: st.cards,
            backup: &st.backup,
            update: &st.update,
            devices: &st.devices,
            night: st.night,
            power: st.power,
            a11y: st.a11y,
            drag: self.drag.map(|d| d.0),
            now: now(),
            status: &self.status,
        };
        if self.reader.is_some() {
            ink::reader::record();
        }
        let (hits, need) = ui::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        (self.hits, self.need, self.view_h) = (hits, need, lh);
        if let Some(r) = &mut self.reader {
            r.show(&self.hits, s * self.zoom, self.hover);
        }
        self.dirty = false;
        let surface = self.window.wl_surface();
        self.sc.set(surface, tw, th);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
        self.pool.shown(buffer);
    }

    /// Send the held slider's value: at most every 60 ms while it moves (a
    /// monitor takes a message per 50 ms), and always when `last`.
    fn slide(&mut self, last: bool) {
        let Some((s, r)) = self.drag else {
            return;
        };
        const GAP: Duration = Duration::from_millis(60);
        let a = s.act((self.pos.0 - r.0) / r.2);
        // Show it at once; the monitor catches up.
        match a {
            dial::Act::Bright(m, b) => {
                if let Some(x) = self.st.mons.get_mut(m) {
                    x.bright = Some(b);
                }
            }
            dial::Act::Warm(k) => self.st.night.kelvin = k,
            _ => {}
        }
        self.dirty = true;
        let wait = GAP.saturating_sub(self.sent.elapsed());
        if !wait.is_zero() {
            if !last {
                return;
            }
            std::thread::sleep(wait);
        }
        self.sent = Instant::now();
        if let Err(e) = self.st.act(a) {
            self.status = e;
        }
    }

    fn key(&mut self, k: ink::keys::Key) {
        use ink::keys::{Key, centre, cycle};
        let at = |h: Option<Hit>| self.hits.iter().find(|x| Some(x.1) == h).map(|x| x.0);
        match (k, self.hover) {
            (Key::Esc, _) => self.exit = true,
            (Key::Next | Key::Prev, h) => {
                let d = if k == Key::Next { 1 } else { -1 };
                // From the open section's name, forward leads into its page (the
                // hits start with it), as Tab leaves a tab list for its panel.
                let h = h.filter(|&h| !(d > 0 && h == Hit::Tab(self.sec)));
                self.hover = cycle(self.hits.iter().map(|x| x.1), h, d);
                // Scroll the focused control into view.
                if let Some(r) = at(self.hover) {
                    let max = (self.need - self.view_h).max(0.0);
                    if r.1 < 0.0 {
                        self.scroll = (self.scroll + r.1 - 8.0).clamp(0.0, max);
                    } else if r.1 + r.3 > self.view_h {
                        self.scroll = (self.scroll + r.1 + r.3 - self.view_h + 8.0).clamp(0.0, max);
                    }
                }
                self.dirty = true;
            }
            (Key::Go, Some(h)) if !matches!(h, Hit::Slide(_)) => {
                if let Some(r) = at(Some(h)) {
                    self.pos = centre(r);
                    self.press();
                }
            }
            (Key::Left | Key::Right, Some(Hit::Slide(s))) => {
                let Some(r) = at(self.hover) else { return };
                let f = match s {
                    ui::Slide::Bright(m) => {
                        let b = self.st.mons.get(m).and_then(|x| x.bright).unwrap_or(0);
                        f32::from(b) / 100.0
                    }
                    ui::Slide::Warm => {
                        let (lo, hi) = dial::night::WARM;
                        f32::from(hi - self.st.night.kelvin) / f32::from(hi - lo)
                    }
                };
                let f = (f + if k == Key::Right { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                (self.drag, self.pos.0) = (Some((s, r)), r.0 + r.2 * f);
                self.slide(true);
                self.drag = None;
            }
            _ => {}
        }
    }

    /// Do what the screen reader asked: move the focus to a control, or press it.
    fn ask(&mut self) {
        for (h, press) in self
            .reader
            .as_mut()
            .map(|r| r.asks(&self.hits))
            .unwrap_or_default()
        {
            (self.hover, self.dirty) = (Some(h), true);
            if press {
                self.key(ink::keys::Key::Go);
            }
        }
    }

    fn motion(&mut self, conn: &Connection) {
        if self.drag.is_some() {
            return self.slide(false);
        }
        let h = ui::hit(&self.hits, self.pos.0, self.pos.1);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
            if let Some(p) = &self.pointer {
                let icon = if h.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                let _ = p.set_cursor(conn, icon);
            }
        }
    }
}

/// Render a section with sample data to a PPM file, for checking the look.
fn preview(sec: Sec, out: &str, welcome: bool) -> Res<()> {
    let mons = vec![display::Monitor {
        name: "DP-1".into(),
        about: "Ultrawide 34\"".into(),
        res: "3440x1440".into(),
        hz: 165.0,
        scale: 1.6,
        scales: display::scales("3440x1440"),
        modes: vec![
            ("3440x1440".into(), vec![165.0, 144.0, 120.0, 100.0, 60.0]),
            ("2560x1440".into(), vec![120.0, 60.0]),
            ("2560x1080".into(), vec![60.0]),
            ("1920x1080".into(), vec![120.0, 60.0]),
            ("1280x720".into(), vec![60.0]),
        ],
        vrr: 3,
        vrr_ok: true,
        hdr: false,
        hdr_ok: true,
        bright: Some(62),
    }];
    let nn = |ssid: &str, signal, secure, active, known| net::Net {
        ssid: ssid.into(),
        signal,
        secure,
        active,
        known,
    };
    let netst = net::State {
        wifi: Some(true),
        wired: None,
        nets: vec![
            nn("Studio", 82, true, true, true),
            nn("Studio 5G", 74, true, false, true),
            nn("Cafe Guest", 51, false, false, false),
            nn("Neighbour", 33, true, false, false),
        ],
    };
    let catalog: Vec<host::Module> = [
        (
            "gaming",
            "Low-latency game rules, NTSYNC, performance CPU preference",
        ),
        ("1password", "1Password app, CLI and SSH agent"),
        ("tune", "YouTube Music without a browser"),
        ("nopasswd", "sudo without a password, for unattended agents"),
        (
            "claude",
            "Claude Code and the Claude app, their sessions on live cards",
        ),
        ("codex", "OpenAI Codex CLI, its sessions on live cards"),
        ("gemini", "Google Gemini CLI, its sessions on live cards"),
    ]
    .iter()
    .map(|(n, a)| host::Module {
        name: (*n).into(),
        about: (*a).into(),
    })
    .collect();
    let th = |n: &str, light, bg, fg, accent| themes::Theme {
        name: n.into(),
        light,
        bg,
        fg,
        accent,
    };
    let tl = vec![
        th("agent-os", false, 0x141419, 0xb5b6c2, 0x8a93ff),
        th("catppuccin", false, 0x1e1e2e, 0xcdd6f4, 0xcba6f7),
        th("gruvbox", false, 0x282828, 0xebdbb2, 0xd79921),
        th("nord", false, 0x2e3440, 0xd8dee9, 0x88c0d0),
        th("tokyo-night", false, 0x1a1b26, 0xc0caf5, 0x7aa2f7),
        th("agent-os-light", true, 0xf4f4f7, 0x34343c, 0x2b39c0),
    ];
    let (t, font, s) = (theme::Theme::load(), ink::font("").ok_or("no font")?, 2.0);
    let on = ["gaming", "tune", "backup", "power", "updates", "a11y"]
        .map(String::from)
        .to_vec();
    let applied = ["gaming", "backup", "power", "updates", "a11y"]
        .map(String::from)
        .to_vec();
    let dev = |n: &str, ago: u64| dial::companion::Device {
        hash: "0".repeat(40),
        when: now() - ago,
        name: n.into(),
    };
    let devices = vec![dev("iPad", 9 * 86_400), dev("Android tablet", 2 * 3600)];
    let v = ui::View {
        t: &t,
        font: &font,
        scale: s,
        w: 760.0,
        h: 600.0,
        hover: None,
        sec,
        scroll: 0.0,
        mons: &mons,
        sound: Some([
            (
                vec![
                    "None".into(),
                    "Speakers".into(),
                    "Wireless Headphones".into(),
                    "HDMI Audio".into(),
                ],
                1,
            ),
            (
                vec![
                    "Default".into(),
                    "None".into(),
                    "USB Microphone".into(),
                    "Webcam".into(),
                ],
                2,
            ),
        ]),
        net: &netst,
        busy: false,
        themes: &tl,
        current: "agent-os",
        auto: true,
        wall: false,
        agents: &[
            ("claude".into(), "Claude".into(), "claude".into()),
            ("codex".into(), "Codex".into(), "codex".into()),
        ],
        agent: "claude",
        welcome,
        picks: &[
            (4, "Claude".into()),
            (5, "Codex".into()),
            (6, "Gemini".into()),
        ],
        picked: Some(0),
        catalog: &catalog,
        on: &on,
        applied: &applied,
        hw: &[
            (
                "gpu-nvidia-open".into(),
                "NVIDIA GeForce RTX 3070: open kernel modules".into(),
            ),
            (
                "gpu-nvidia".into(),
                "NVIDIA driver: VA-API video, Hyprland settings".into(),
            ),
            ("cpu-intel".into(), "Intel CPU: microcode".into()),
        ],
        pending: true,
        session: (true, 6),
        cards: true,
        backup: &dial::backup::Status {
            set: true,
            last: now() - 3 * 3600,
            state: "ok".into(),
            why: String::new(),
        },
        update: &dial::update::Status {
            state: "avail".into(),
            when: now() - 600,
            release: "v2026.12.17".into(),
            signed: true,
            os: vec![
                "settings: one-command OS updates with rollback".into(),
                "rail: show when an update is ready".into(),
                "fader: keep the output when a headset reconnects".into(),
            ],
            pkgs: [
                ("linux", "6.18.1.arch1-1", "6.18.2.arch1-1"),
                ("mesa", "1:25.3.1-1", "1:25.3.2-1"),
                ("hyprland", "0.57.0-1", "0.57.1-1"),
                ("firefox", "146.0-1", "146.0.1-1"),
            ]
            .map(|(n, a, b)| [n.into(), a.into(), b.into()])
            .into(),
            undo: true,
            ..Default::default()
        },
        devices: &devices,
        night: dial::night::Night {
            mode: 2,
            kelvin: 3800,
        },
        power: dial::power::Power {
            profile: 1,
            sleep: 2,
            game: false,
        },
        a11y: dial::a11y::A11y {
            text: 1.25,
            still: true,
            ..Default::default()
        },
        drag: None,
        now: now(),
        status: "",
    };
    let (w, h) = ((v.w * s) as usize, (v.h * s) as usize);
    let mut buf = vec![0u8; w * h * 4];
    ui::paint(
        &mut draw::Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &v,
    );
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        for k in [2, 1, 0] {
            ppm.push((px[k] as u16 + 0x28 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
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
        self.tile = match c.new_size {
            (Some(w), Some(h)) => Some((w.get() as i32, h.get() as i32)),
            _ => None,
        };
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

/// Raw keyboard without xkbcommon ([`ink::keys`]): Esc closes, Tab and the
/// arrows move between controls, Enter presses, Left and Right move a slider.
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
        // The keymap fd is closed when the event drops.
        match ev {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                app.shift = ink::keys::shift(mods_depressed)
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if let Some(k) = ink::keys::key(key, app.shift) {
                    app.key(k);
                }
            }
            wl_keyboard::Event::Enter { .. } | wl_keyboard::Event::Leave { .. } => {
                let on = matches!(ev, wl_keyboard::Event::Enter { .. });
                if let Some(r) = &mut app.reader {
                    r.focus(on);
                }
            }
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
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } if self.drag.is_some() => {
                    self.slide(true);
                    self.drag = None;
                }
                PointerEventKind::Axis { vertical, .. } if vertical.absolute != 0.0 => {
                    let max = (self.need - self.view_h).max(0.0);
                    let to = (self.scroll + vertical.absolute as f32 / self.zoom).clamp(0.0, max);
                    if to != self.scroll {
                        self.scroll = to;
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
