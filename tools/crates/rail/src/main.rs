//! `rail`: the Agent OS top bar.
//!
//! A single-threaded Wayland layer-shell client. It blocks in poll(2) on the
//! Wayland socket, the Hyprland event socket, an inotify watch for the
//! companion app's marker (`$XDG_RUNTIME_DIR/deck`), glance's state
//! (`$XDG_RUNTIME_DIR/glance`) and the update state
//! (`~/.config/agent-os/update.state`), BlueZ's signals on the system bus (the
//! Bluetooth icon) and, on a laptop, the kernel's power events (charger in or
//! out), and wakes on its own only once a minute for the clock and the
//! battery's charge. It redraws only when something visible
//! changed, into a shared-memory buffer, with no GPU context.

mod clock;
mod config;
use ink::draw;
mod hypr;
mod preview;
mod ui;

use std::num::NonZeroU32;
use std::os::fd::AsFd;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use ab_glyph::FontVec;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface, wl_touch},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            BTN_LEFT, BTN_RIGHT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
        touch::TouchHandler,
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use config::Config;
use ui::Action;
use wayland_protocols_hyprland::toplevel_export::v1::client::hyprland_toplevel_export_manager_v1::HyprlandToplevelExportManagerV1;

fn main() -> ExitCode {
    ink::log_panics("rail");
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None => {}
        Some("--preview") => {
            let out = args.next().unwrap_or_else(|| "rail.ppm".into());
            return preview(&out);
        }
        Some("-V" | "--version") => {
            println!("rail {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
    }
    // A bar that leaves says why, in the journal: nothing restarts it.
    match run() {
        Ok(()) => {
            ink::journal("rail", 5, "exited");
            ExitCode::SUCCESS
        }
        Err(e) => {
            ink::journal("rail", 3, &e.to_string());
            ExitCode::FAILURE
        }
    }
}

const HELP: &str = "\
usage: rail [--preview FILE.ppm | --version]

Top bar for Hyprland. Config: ~/.config/rail/config
  --preview FILE   render the bar to a PPM image (no Wayland needed)
";

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Bar {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    layer_shell: LayerShell,
    /// The bar closed with no screen to move to: open it when one comes.
    lost: bool,
    export: Option<HyprlandToplevelExportManagerV1>,
    preview: Option<preview::Preview>,
    pointer: Option<ThemedPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// Touch id -> action under the finger when it went down.
    touches: Vec<(i32, Option<Action>)>,

    cfg: Config,
    font: Option<FontVec>,
    theme: ui::Theme,
    zone: clock::Zone,
    clock: String,
    hypr: Option<hypr::Hypr>,
    hs: hypr::State,
    /// Watches for deck's marker; `companion` is whether the companion app is connected.
    watch: Option<rustix::fd::OwnedFd>,
    companion: bool,
    /// Whether you have an agent, read again with the clock each minute.
    agent: bool,
    /// glance's notifications and agent sessions (ui::View::live).
    live: (usize, usize, usize),
    /// Module power's profile (ui::View::power).
    power: Option<u8>,
    /// scripts/update's state, when it has something to show.
    update: Option<ui::Upd>,
    /// Module beam: recording 1, live 2.
    cast: u8,
    /// BlueZ's state, kept current from its signals; None without a system bus.
    bt: Option<(pair::dbus::Bus, pair::bluez::Bt)>,
    /// The system battery, the kernel's power events and when the charge was
    /// last read; None on a desktop.
    bat: Option<(dial::battery::Battery, rustix::fd::OwnedFd, Instant)>,

    width: u32,
    height: u32,
    scaler: ink::scale::Scaler,
    sc: ink::scale::Scale,
    configured: bool,
    dirty: bool,
    hover: Option<Action>,
    /// Motion: the workspace marker's x and width, and the hover tint's
    /// strength for `tinted`. They step only while moving; at rest nothing wakes.
    glide: [ink::Spring; 3],
    tinted: Option<Action>,
    moving: bool,
    tick: Instant,
    hits: Vec<ui::Hit>,
    /// The last full frame, and the trace of agents at work: between redraws only
    /// it moves, drawn into that frame again once the compositor lets it go.
    last: Option<smithay_client_toolkit::shm::slot::Buffer>,
    trace: Option<ink::draw::LiveTrace>,
    /// When the trace last moved.
    beat: Instant,
    /// The compositor showed the last trace step: false while a step waits unseen
    /// (locked or hidden), so the trace stops until the bar is on screen again.
    shown: bool,
    /// Trace steps so far, for [`ink::SEEN_EVERY`].
    steps: u32,
}

/// Frame interval while something glides (~165 Hz).
const FRAME: std::time::Duration = std::time::Duration::from_millis(6);

fn run() -> Res<()> {
    let cfg = Config::load();
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;

    let layer = new_layer(&compositor, &layer_shell, &qh, cfg.tall());
    let scaler = ink::scale::Scaler::bind(&globals, &qh);
    let sc = scaler.surface(layer.wl_surface(), &qh);

    let font = ink::font(&cfg.font);
    if font.is_none() {
        eprintln!("rail: no font found; set `font = /path/to/font.ttf` in the config");
    }
    let hypr = hypr::Hypr::connect();
    let hs = hypr.as_ref().map(hypr::Hypr::snapshot).unwrap_or_default();
    let zone = clock::Zone::load();
    let clock = clock::format(&zone, clock::now());

    let mut bar = Bar {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new(3440 * 34 * 4, &shm)?,
        compositor,
        shm,
        layer,
        export: globals.bind(&qh, 1..=2, preview::Cap).ok(),
        layer_shell,
        lost: false,
        preview: None,
        pointer: None,
        touch: None,
        touches: Vec::new(),
        cfg,
        font,
        theme: ui::Theme::load(),
        zone,
        clock,
        hypr,
        hs,
        watch: companion_watch(),
        companion: companion_marker().exists(),
        agent: agent(),
        live: live(),
        power: power(),
        update: update(),
        cast: cast(),
        bt: pair::dbus::Bus::system().ok().map(|mut b| {
            // The bar only watches: bluetoothd starts when something uses it.
            b.start = false;
            let bt = pair::bluez::Bt::open(&mut b).unwrap_or_default();
            (b, bt)
        }),
        bat: dial::battery::battery()
            .zip(dial::battery::watch())
            .map(|(b, w)| (b, w, Instant::now())),
        width: 0,
        height: 0,
        scaler,
        sc,
        configured: false,
        dirty: true,
        hover: None,
        glide: Default::default(),
        tinted: None,
        moving: false,
        tick: Instant::now(),
        hits: Vec::new(),
        last: None,
        trace: None,
        beat: Instant::now(),
        shown: true,
        steps: 0,
    };

    loop {
        queue.dispatch_pending(&mut bar)?;
        bar.animate();
        if bar.dirty {
            bar.draw();
        }
        bar.pulse(&qh);
        if bar.preview.as_ref().is_some_and(|p| p.dirty) {
            bar.preview_draw();
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };

        let mut timeout_ms = if bar.cfg.clock || bar.bat.is_some() {
            clock::ms_to_next_minute()
        } else {
            3_600_000
        };
        if let Some(due) = bar.preview.as_ref().and_then(|p| p.due) {
            timeout_ms =
                timeout_ms.min(due.saturating_duration_since(Instant::now()).as_millis() as u64);
        }
        if bar.moving {
            // The next frame of a glide.
            timeout_ms = FRAME.saturating_sub(bar.tick.elapsed()).as_millis() as u64;
        }
        if bar.beating() {
            // The agents' trace's next step.
            let due = ink::PULSE_FRAME.saturating_sub(bar.beat.elapsed());
            timeout_ms = timeout_ms.min(due.as_millis() as u64);
        }
        let ts = Timespec {
            tv_sec: (timeout_ms / 1000) as _,
            tv_nsec: ((timeout_ms % 1000) * 1_000_000) as _,
        };
        let (wl_ready, hypr_ready, bt_ready, bat_ready) = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![PollFd::new(&wl_fd, PollFlags::IN)];
            // Each optional source's place in `fds`, if it is there.
            let mut at = [None; 4];
            let srcs = [
                bar.hypr
                    .as_ref()
                    .and_then(|h| h.events.as_ref())
                    .map(|s| s.as_fd()),
                bar.watch.as_ref().map(|w| w.as_fd()),
                bar.bt.as_ref().map(|(b, _)| b.as_fd()),
                bar.bat.as_ref().map(|(_, w, _)| w.as_fd()),
            ];
            for (i, fd) in srcs.into_iter().enumerate() {
                if let Some(fd) = fd {
                    at[i] = Some(fds.len());
                    fds.push(PollFd::from_borrowed_fd(fd, PollFlags::IN));
                }
            }
            let [ev, watch, bt, bat] = at;
            match poll(&mut fds, Some(&ts)) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let ready = |i: Option<usize>| i.is_some_and(|i| !fds[i].revents().is_empty());
            if ready(watch) {
                // Drain the events; the marker's presence is the state.
                let mut b = [0u8; 1024];
                while bar
                    .watch
                    .as_ref()
                    .is_some_and(|w| rustix::io::read(w, &mut b).is_ok())
                {}
                let on = companion_marker().exists();
                let (l, p, u, k) = (live(), power(), update(), cast());
                bar.dirty |= on != bar.companion
                    || l != bar.live
                    || p != bar.power
                    || u != bar.update
                    || k != bar.cast;
                (bar.companion, bar.live, bar.power, bar.update, bar.cast) = (on, l, p, u, k);
            }
            (ready(Some(0)), ready(ev), ready(bt), ready(bat))
        };
        if bt_ready && let Some((b, bt)) = bar.bt.as_mut() {
            let before = bt.summary();
            match b.read() {
                Ok(msgs) => {
                    for m in msgs {
                        let _ = bt.update(b, &m);
                    }
                    bar.dirty |= bt.summary() != before;
                }
                // The system bus went away: drop the icon.
                Err(_) => {
                    bar.bt = None;
                    bar.dirty = true;
                }
            }
        }

        if wl_ready {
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

        if hypr_ready && let Some(h) = bar.hypr.as_mut() {
            let (changed, alive) = h.read_events(&mut bar.hs);
            bar.dirty |= changed;
            if std::mem::take(&mut bar.hs.reloaded) {
                bar.theme = ui::Theme::load();
                bar.resize();
            }
            if !alive {
                // Hyprland went away; the session is ending.
                return Ok(());
            }
        }

        bar.preview_tick(&qh);

        // The charge, on a power event or once a minute.
        if let Some((b, w, at)) = bar.bat.as_mut()
            && ((bat_ready && dial::battery::changed(&*w)) || at.elapsed().as_secs() >= 59)
        {
            *at = Instant::now();
            if let Some(now) = dial::battery::battery() {
                bar.dirty |= now != *b;
                *b = now;
            }
        }

        if bar.cfg.clock {
            let now = clock::format(&bar.zone, clock::now());
            if now != bar.clock {
                bar.clock = now;
                bar.agent = agent();
                bar.dirty = true;
            }
        }
    }
}

impl Bar {
    fn draw(&mut self) {
        if !self.configured || self.width == 0 {
            return;
        }
        self.dirty = false;
        let (s, k) = (self.sc.get(), self.k());
        let (pw, ph) = self.sc.px(self.width as i32, self.height as i32);
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("rail: could not allocate a {pw}x{ph} buffer");
            return;
        };
        let mut canvas = draw::Canvas {
            buf,
            w: pw as usize,
            h: ph as usize,
        };
        let view = ui::View {
            width: (self.width as f32 / k).round() as u32,
            height: self.cfg.height,
            scale: s * k,
            workspaces: if self.cfg.workspaces {
                &self.hs.workspaces
            } else {
                &[]
            },
            active: self.hs.active,
            fullscreen: self.hs.fullscreen,
            clock: self.cfg.clock.then_some(self.clock.as_str()),
            companion: self.companion,
            agent: self.agent,
            live: self.live,
            power: self.power,
            bluetooth: self.bt.as_ref().and_then(|b| b.1.summary()),
            battery: self.bat.as_ref().map(|b| b.0),
            update: self.update,
            cast: self.cast,
            hover: self.tinted.map(|a| (a, self.glide[2].x)),
            marker: (self.glide[0].x, self.glide[1].x),
            font: self.font.as_ref(),
            font_size: self.cfg.font_size,
            theme: self.theme,
            at: ink::pulse(),
        };
        (self.hits, self.trace) = ui::paint(&mut canvas, &view);
        self.beat = Instant::now();
        let surface = self.layer.wl_surface();
        self.sc.set(surface, self.width as i32, self.height as i32);
        surface.damage_buffer(0, 0, pw, ph);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
        self.last = Some(buffer);
    }

    /// An agent works and the bar can be seen (no fullscreen window over it, and
    /// the last step was shown).
    fn beating(&self) -> bool {
        self.trace.is_some() && !self.hs.fullscreen && self.shown && ink::beats()
    }

    /// Step the agents' trace when due: only its pixels are drawn and sent. If the
    /// compositor still holds the last frame, draw it all.
    fn pulse(&mut self, qh: &QueueHandle<Self>) {
        if !self.beating() || self.dirty || self.beat.elapsed() < ink::PULSE_FRAME {
            return;
        }
        self.beat = Instant::now();
        let (Some(b), Some(l)) = (&self.last, &self.trace) else {
            return;
        };
        let (w, h) = (b.stride() as usize / 4, b.height() as usize);
        let Some(buf) = b.canvas(&mut self.pool) else {
            self.dirty = true;
            return;
        };
        l.step(&mut draw::Canvas { buf, w, h }, ink::pulse());
        let surface = self.layer.wl_surface();
        let (x, y, w, h) = l.px;
        surface.damage_buffer(x as i32, y as i32, w as i32, h as i32);
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(ink::SEEN_EVERY) {
            surface.frame(
                qh,
                smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
            );
            self.shown = false;
        }
        if b.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }

    /// Text and controls times this (accessibility): the bar is that much taller
    /// than its configured height, and its layout is drawn that much larger.
    fn k(&self) -> f32 {
        if self.height == 0 {
            return 1.0;
        }
        self.height as f32 / self.cfg.height.max(1) as f32
    }

    /// The action under surface-local `x`.
    fn at(&self, x: f64) -> Option<Action> {
        ui::hit_at(&self.hits, x / f64::from(self.k()))
    }

    /// Ask for the height the text scale wants, once it changed.
    fn resize(&mut self) {
        let h = self.cfg.tall();
        if self.configured && h != self.height {
            self.layer.set_size(0, h);
            self.layer.set_exclusive_zone(h as i32);
            self.layer.commit();
        }
    }

    /// Step the marker toward the active workspace and the hover tint toward
    /// the pointer; mark the bar dirty while either moves.
    fn animate(&mut self) {
        let target = self
            .font
            .as_ref()
            .filter(|_| self.cfg.workspaces)
            .and_then(|f| {
                let s = self.sc.get() * self.k();
                ui::slots(
                    f,
                    self.cfg.font_size,
                    s,
                    self.cfg.height as f32,
                    &self.hs.workspaces,
                )
                .into_iter()
                .find(|t| t.0 == self.hs.active)
            });
        let (tx, tw) = target.map_or((0.0, 0.0), |t| (t.1, t.2));
        if self.glide[1].x == 0.0 || tw == 0.0 {
            // First sight (or no workspaces): appear in place, no glide.
            self.glide[0] = ink::Spring { x: tx, v: 0.0 };
            self.glide[1] = ink::Spring { x: tw, v: 0.0 };
        }
        if self.hover.is_some() {
            self.tinted = self.hover;
        }
        let now = Instant::now();
        if self.moving && now - self.tick < FRAME {
            return; // a Wayland event between frames: wait for the frame
        }
        let dt = if self.moving {
            (now - self.tick).as_secs_f32().min(0.05)
        } else {
            0.006
        };
        self.tick = now;
        let (mo, mz) = ink::MOVE;
        let (fo, fz) = ink::FADE;
        // Settled once within a fraction of a pixel (or 1% of the tint): stop
        // drawing frames nobody can tell apart.
        let mut go = |i: usize, t: f32, (o, z): (f32, f32), eps: f32| {
            let sp = &mut self.glide[i];
            sp.step(t, o, z, dt) && ((sp.x - t).abs() > eps || sp.v.abs() > eps * 20.0) || {
                *sp = ink::Spring { x: t, v: 0.0 };
                false
            }
        };
        let a = go(0, tx, (mo, mz), 0.2);
        let b = go(1, tw, (mo, mz), 0.2);
        let c = go(2, self.hover.is_some() as u8 as f32, (fo, fz), 0.01);
        self.moving = a | b | c;
        self.dirty |= self.moving;
    }

    fn activate(&mut self, action: Action) {
        match action {
            Action::Agent => spawn("~/.local/bin/roster open"),
            Action::Bluetooth => {
                spawn(r#"hyprctl dispatch 'hl.dsp.focus({ workspace = "name:modules" })'"#)
            }
            Action::DayNight => spawn("~/.config/agent-os/repo/scripts/daynight toggle"),
            Action::Power => spawn("~/.config/agent-os/repo/scripts/power next"),
            Action::Center => spawn("~/.local/bin/glance center"),
            Action::Update => spawn("~/.local/bin/dial updates"),
            Action::Cast => spawn("~/.local/bin/beam stop"),
            Action::Fullscreen => {
                if let Some(h) = self.hypr.as_mut() {
                    h.dispatch(&hypr::Dispatch::Fullscreen);
                }
            }
            Action::Workspace(n) => {
                if let Some(h) = self.hypr.as_mut() {
                    h.dispatch(&hypr::Dispatch::Workspace(n));
                }
            }
        }
    }

    /// Highlight `h`; with a queue handle (pointer, not touch) also open or
    /// close the workspace preview.
    fn set_hover(&mut self, qh: Option<&QueueHandle<Self>>, h: Option<Action>) {
        if self.hover == h {
            return;
        }
        self.hover = h;
        self.dirty = true;
        match (qh, h) {
            (Some(qh), Some(Action::Workspace(n))) => {
                let x = self
                    .hits
                    .iter()
                    .find(|t| t.action == Action::Workspace(n))
                    .map_or(0.0, |t| t.x0);
                self.preview_open(qh, n, x);
            }
            _ => self.preview = None,
        }
    }
}

/// Run a shell command fully detached. `setsid -f` forks and exits at once,
/// so waiting on it reaps it immediately and no zombie is left behind.
fn companion_marker() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, Into::into)
        .join("deck")
}

/// Module power: the profile in use (0 saver, 1 balanced, 2 performance, also
/// while a game holds it), from `scripts/power`'s and game mode's runtime files;
/// None when the module is off.
fn power() -> Option<u8> {
    let p = std::fs::read_to_string(companion_marker().with_file_name("agent-os-power")).ok()?;
    if companion_marker().with_file_name("agent-os-game").exists() {
        return Some(2);
    }
    Some(match p.trim() {
        "power-saver" => 0,
        "performance" => 2,
        _ => 1,
    })
}

/// glance's state file: "<unread> <working> <asking>".
fn live() -> (usize, usize, usize) {
    let p = companion_marker().with_file_name("glance");
    let s = std::fs::read_to_string(p).unwrap_or_default();
    let mut n = s.split_whitespace().map(|v| v.parse().unwrap_or(0));
    (
        n.next().unwrap_or(0),
        n.next().unwrap_or(0),
        n.next().unwrap_or(0),
    )
}

/// beam's runtime file (module `beam`): `rec`, `live` or both while on.
fn cast() -> u8 {
    let s = std::fs::read_to_string(companion_marker().with_file_name("beam")).unwrap_or_default();
    s.contains("rec") as u8 | (s.contains("live") as u8) << 1
}

/// scripts/update's state (module `updates`; absent without it).
fn update() -> Option<ui::Upd> {
    let p = std::path::Path::new(&std::env::var_os("HOME")?).join(".config/agent-os/update.state");
    ui::Upd::from_state(&std::fs::read_to_string(p).ok()?)
}

/// inotify on the runtime dir: deck creates and removes its marker there,
/// glance rewrites its state there; and on ~/.config/agent-os, where
/// scripts/update moves its new state into place.
fn companion_watch() -> Option<rustix::fd::OwnedFd> {
    use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
    let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?;
    let dir = companion_marker();
    let w = WatchFlags::CREATE | WatchFlags::DELETE | WatchFlags::CLOSE_WRITE;
    add_watch(&fd, dir.parent()?, w).ok()?;
    if let Some(h) = std::env::var_os("HOME") {
        let aos = std::path::Path::new(&h).join(".config/agent-os");
        let _ = add_watch(&fd, aos, WatchFlags::MOVED_TO | WatchFlags::CLOSE_WRITE);
    }
    Some(fd)
}

fn spawn(cmd: &str) {
    let r = Command::new("setsid")
        .args(["-f", "sh", "-c", cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(e) = r {
        eprintln!("rail: could not run '{cmd}': {e}");
    }
}

/// Render the bar to a binary PPM without Wayland, for checking the look.
fn preview(out: &str) -> ExitCode {
    let cfg = Config::load();
    let font = ink::font(&cfg.font);
    let zone = clock::Zone::load();
    let clock = clock::format(&zone, clock::now());
    let (w, h, s) = (1280u32, cfg.height, 2i32);
    let mut buf = vec![0u8; (w * h) as usize * 4 * (s * s) as usize];
    let mut canvas = draw::Canvas {
        buf: &mut buf,
        w: (w as i32 * s) as usize,
        h: (h as i32 * s) as usize,
    };
    let ws = [1, 2, 3, 5, hypr::MODULES];
    ui::paint(
        &mut canvas,
        &ui::View {
            width: w,
            height: h,
            scale: s as f32,
            workspaces: &ws,
            active: 2,
            fullscreen: false,
            clock: Some(&clock),
            companion: true,
            agent: agent(),
            live: (2, 1, 1),
            power: Some(1),
            bluetooth: Some((true, 1)),
            battery: dial::battery::battery(),
            update: Some(ui::Upd::Ready),
            cast: 3,
            hover: Some((Action::Workspace(3), 1.0)),
            marker: font.as_ref().map_or((0.0, 0.0), |f| {
                let t = ui::slots(f, cfg.font_size, s as f32, h as f32, &ws)[1];
                (t.1, t.2)
            }),
            font: font.as_ref(),
            font_size: cfg.font_size,
            theme: ui::Theme::load(),
            at: 0.0,
        },
    );
    let mut ppm = format!("P6 {} {} 255\n", w as i32 * s, h as i32 * s).into_bytes();
    for px in buf.as_chunks::<4>().0.iter() {
        // Composite the premultiplied pixel over a dark wallpaper grey.
        let a = px[3] as u16;
        let under = 0x30u16;
        for k in [2, 1, 0] {
            ppm.push((px[k] as u16 + under * (255 - a) / 255).min(255) as u8);
        }
    }
    match std::fs::write(out, ppm) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rail: {out}: {e}");
            ExitCode::FAILURE
        }
    }
}

impl ink::scale::Scaled for Bar {
    fn rescaled(&mut self, surface: &wl_surface::WlSurface) {
        match self
            .preview
            .as_mut()
            .filter(|p| p.layer.wl_surface() == surface)
        {
            Some(p) => p.dirty = true,
            None => self.dirty = true,
        }
    }
}

impl CompositorHandler for Bar {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        match self
            .preview
            .as_mut()
            .filter(|p| p.layer.wl_surface() == surface)
        {
            Some(p) => (p.sc.whole(factor), p.dirty = true),
            None => (self.sc.whole(factor), self.dirty = true),
        };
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

impl OutputHandler for Bar {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: wl_output::WlOutput) {
        if self.lost {
            self.reopen(qh);
        }
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

/// The bar's layer: along the top, its height kept clear of windows.
fn new_layer(
    c: &CompositorState,
    shell: &LayerShell,
    qh: &QueueHandle<Bar>,
    h: u32,
) -> LayerSurface {
    let layer =
        shell.create_layer_surface(qh, c.create_surface(qh), Layer::Top, Some("rail"), None);
    layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
    layer.set_size(0, h);
    layer.set_exclusive_zone(h as i32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.commit();
    layer
}

impl Bar {
    /// Open the bar again after its screen went away (unplugged, or woken from
    /// sleep and re-added): on another screen now, or on the next one to appear.
    fn reopen(&mut self, qh: &QueueHandle<Self>) {
        self.lost = self.output.outputs().next().is_none();
        if !self.lost {
            self.layer = new_layer(&self.compositor, &self.layer_shell, qh, self.cfg.tall());
            self.sc = self.scaler.surface(self.layer.wl_surface(), qh);
            (self.configured, self.last, self.shown) = (false, None, true);
        }
    }
}

impl LayerShellHandler for Bar {
    fn closed(&mut self, _: &Connection, qh: &QueueHandle<Self>, l: &LayerSurface) {
        if self.preview.as_ref().is_some_and(|p| &p.layer == l) {
            self.preview = None;
        } else {
            self.reopen(qh);
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        l: &LayerSurface,
        cfg: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(p) = self.preview.as_mut().filter(|p| &p.layer == l) {
            p.configured = true;
            p.dirty = true;
            return;
        }
        let w = NonZeroU32::new(cfg.new_size.0).map_or(1920, NonZeroU32::get);
        let h = NonZeroU32::new(cfg.new_size.1).map_or(self.cfg.height, NonZeroU32::get);
        if (w, h) != (self.width, self.height) || !self.configured {
            self.width = w;
            self.height = h;
            self.configured = true;
            self.dirty = true;
        }
    }
}

impl SeatHandler for Bar {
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
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat.get_touch(qh, &seat).ok();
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
        if cap == Capability::Touch
            && let Some(t) = self.touch.take()
        {
            t.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for Bar {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            if &ev.surface != self.layer.wl_surface() {
                continue;
            }
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let h = self.at(ev.position.0);
                    if let Some(p) = &self.pointer {
                        let icon = if h.is_some() {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Default
                        };
                        let _ = p.set_cursor(conn, icon);
                    }
                    self.set_hover(Some(qh), h);
                }
                PointerEventKind::Leave { .. } => self.set_hover(Some(qh), None),
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    if let Some(a) = self.at(ev.position.0) {
                        self.activate(a);
                    }
                }
                // On the agents or the bell: show or hide the live cards.
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } if self.at(ev.position.0) == Some(Action::Center) => {
                    spawn("~/.local/bin/glance cards");
                }
                _ => {}
            }
        }
    }
}

impl TouchHandler for Bar {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        pos: (f64, f64),
    ) {
        if &surface == self.layer.wl_surface() {
            let a = self.at(pos.0);
            self.touches.retain(|t| t.0 != id);
            self.touches.push((id, a));
            self.set_hover(None, a);
        }
    }

    fn up(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        id: i32,
    ) {
        if let Some(i) = self.touches.iter().position(|t| t.0 == id) {
            let (_, a) = self.touches.swap_remove(i);
            self.set_hover(None, None);
            if let Some(a) = a {
                self.activate(a);
            }
        }
    }

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        id: i32,
        pos: (f64, f64),
    ) {
        // Sliding off a button cancels the tap.
        let under = self.at(pos.0);
        if let Some(t) = self.touches.iter_mut().find(|t| t.0 == id)
            && t.1 != under
        {
            t.1 = None;
        }
    }

    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }
    fn orientation(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
    ) {
    }

    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {
        self.touches.clear();
        self.set_hover(None, None);
    }
}

impl ShmHandler for Bar {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Bar {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Bar);
smithay_client_toolkit::delegate_dispatch2!(Bar);

/// Whether an agent is known: the spark is lit, else dim.
fn agent() -> bool {
    roster::active().is_some()
}
