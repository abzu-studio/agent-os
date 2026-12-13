//! `fader`: the Agent OS mixer.
//!
//! A module: a tiled window on the modules workspace (Super+`) that lays
//! itself out to fill its tile, closed with Esc. Single-threaded: it blocks in poll(2) on the
//! Wayland socket and a PulseAudio connection (devices and apps). The mix
//! itself and the meters live in shared memory with the engine (`fader::mix`).
//! Meters repaint only their own rectangles, at most 30 times a second, and only
//! while the mixer is on screen.

use ink::draw;
use ink::theme;
mod ui;

use std::process::ExitCode;
use std::time::{Duration, Instant};

const METER_FRAME: Duration = Duration::from_millis(33);

use ab_glyph::FontVec;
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

use fader::mix::{self, BUS, GAIN, N, Shared};
use fader::pa;
use pa::{Model, Res, Set};
use ui::{Drag, Hit};

const HELP: &str = "\
usage: fader [--restore | --latency low|normal | --preview FILE.ppm [WxH[@SCALE]] | --version]

Agent OS mixer. Run without arguments to open it; Esc closes it.
  --restore        make sure no fader node is the default device (run at login)
  --latency MODE   low: 5 ms audio for every app (the header's \"5 ms\"); normal
  --preview FILE   render the mixer to a PPM image (no Wayland needed), at a
                   tile of WxH logical pixels and SCALE if given
";

fn main() -> ExitCode {
    ink::log_panics("fader");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--restore") => pa::restore(),
        Some("--latency") => match args.next().as_deref() {
            Some(m @ ("low" | "normal")) => mix::Shared::open()
                .map(|s| s.set_low_latency(m == "low"))
                .map_err(Into::into),
            _ => Err("--latency low|normal".into()),
        },
        Some("--preview") => {
            let out = args.next().unwrap_or_else(|| "fader.ppm".into());
            preview(&out, args.next().as_deref().and_then(tile))
        }
        Some("-V" | "--version") => {
            println!("fader {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("fader: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Mixer {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: ink::shm::Pool,
    window: Window,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Shift held (Shift+Tab steps back).
    shift: bool,

    pa: pa::Conn,
    mix: &'static Shared,
    model: Model,
    rec: [bool; BUS],
    presets: [bool; 4],
    theme: theme::Theme,
    font: FontVec,

    sc: ink::scale::Scale,
    /// The window's logical size, layout units per logical pixel (`zoom`),
    /// pixels per layout unit, and the layout that fills the window.
    tile: (i32, i32),
    zoom: f32,
    px: f32,
    geo: ui::Geo,
    configured: bool,
    /// Full repaint needed / only the meters changed / waiting for a frame.
    dirty: bool,
    meters_dirty: bool,
    frame_pending: bool,
    save: bool,
    exit: bool,
    /// The params last drawn: deck can change them too.
    seen: Vec<u8>,
    /// The panel without meters, and what is on screen.
    base: Vec<u8>,
    /// The bare panel (cached) and a scratch canvas for repainting one strip.
    bg: Vec<u8>,
    work: Vec<u8>,
    /// Strips to repaint alone (a fader or knob moved), one bit each.
    strips: u16,
    img: Vec<u8>,
    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    /// The screen reader's view (module a11y, screen reader on).
    reader: Option<ink::reader::Reader>,
    drag: Option<Drag>,
    /// The strip whose device list is open.
    menu: Option<usize>,
    pos: (f32, f32),
    /// Displayed meter levels, which fall back smoothly between readings.
    level: [[f32; 2]; N],
    tick: Instant,
    /// Each fader knob's press spring, and when they last stepped.
    press: [ink::Spring; N],
    kpress: (Option<(usize, usize)>, ink::Spring),
    stepped: Instant,
}

fn run() -> Res<()> {
    let mut pa = pa::Conn::watch("fader")?;
    let model = Model::load(&mut pa)?;
    let mix = Shared::open()?;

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
    window.set_app_id("fader");
    window.set_title("Fader");
    window.commit();

    let mut mx = Mixer {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: Default::default(),
        compositor,
        shm,
        window,
        pointer: None,
        keyboard: None,
        shift: false,
        pa,
        mix,
        rec: mix::recording(),
        presets: mix::presets(),
        model,
        theme: theme::Theme::load(),
        font: ink::font("").ok_or("no font found")?,
        sc,
        tile: (ui::W as i32, ui::H as i32),
        zoom: 1.0,
        px: 1.0,
        geo: ui::Geo::fit(ui::W, ui::H, 1.0).0,
        configured: false,
        dirty: true,
        meters_dirty: false,
        frame_pending: false,
        save: false,
        exit: false,
        seen: Vec::new(),
        base: Vec::new(),
        bg: Vec::new(),
        work: Vec::new(),
        strips: 0,
        img: Vec::new(),
        hits: Vec::new(),
        hover: None,
        reader: ink::reader::Reader::new("Fader"),
        drag: None,
        menu: None,
        pos: (0.0, 0.0),
        level: [[0.0; 2]; N],
        tick: Instant::now(),
        press: Default::default(),
        kpress: Default::default(),
        stepped: Instant::now(),
    };

    let watch = ink::ThemeWatch::new()?;
    while !mx.exit {
        queue.dispatch_pending(&mut mx)?;
        if mx.pa.changed {
            mx.model.reload(&mut mx.pa)?;
            mx.dirty = true;
        }
        if mx.save && mx.drag.is_none() {
            mx.save = false;
            mx.mix.save("live");
        }
        // Knobs: thicken while held, settle after; a frame each while they move.
        let moving = mx.step_press();
        // Meters: read the engine's peaks at most once per METER_FRAME, and only after
        // the compositor has shown the last frame. A hidden or locked mixer gets no
        // frame callbacks, so it sleeps in poll until it is on screen again.
        // Timed from the last read, not the last draw: quiet meters draw nothing.
        let wait = (!mx.frame_pending).then(|| METER_FRAME.saturating_sub(mx.tick.elapsed()));
        let due = wait.is_some_and(|w| w.is_zero());
        if due {
            mx.meter();
        }
        if !mx.frame_pending && (mx.dirty || mx.strips != 0 || (mx.meters_dirty && due)) {
            mx.draw(&qh);
        } else if due {
            mx.next_frame(&qh);
        }
        mx.pool.trim();
        queue.flush()?;
        if mx.pa.buffered() {
            mx.pa.packet()?;
            continue;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let wait = if moving {
            Some(wait.map_or(Duration::from_millis(6), |w| {
                w.min(Duration::from_millis(6))
            }))
        } else {
            wait
        };
        let ts = mx.pool.wait(wait.map(|w| w.max(Duration::from_millis(1))));
        let (wl, ctl, th, rd) = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(mx.pa.fd(), PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            if let Some(r) = &mx.reader {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
            }
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(0), r(1), r(2), r(3))
        };
        if rd {
            mx.ask();
        }
        if th && watch.fired() {
            mx.theme = theme::Theme::load();
            ink::reader::sync(&mut mx.reader, "Fader");
            mx.bg.clear(); // the cached empty panel is in the old colours
            mx.dirty = true;
        }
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
        if ctl {
            mx.pa.packet()?;
        }
    }
    if mx.save {
        mx.mix.save("live");
    }
    Ok(())
}

impl Mixer {
    /// Step each slider knob's spring: half thick on hover, fully while dragged,
    /// back to a hairline otherwise. One knob at a time: it settles before
    /// moving to another knob. True while any moves.
    fn step_press(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.stepped).as_secs_f32().min(0.05);
        self.stepped = now;
        let (o, z) = ink::PRESS;
        let goal = |held: bool, hover: bool| {
            if held {
                1.0
            } else if hover {
                0.5
            } else {
                0.0
            }
        };
        let mut moving = false;
        for (c, p) in self.press.iter_mut().enumerate() {
            let g = goal(
                self.drag == Some(Drag::Fader(c)),
                self.hover == Some(Hit::Fader(c)),
            );
            if p.step(g, o, z, dt) {
                self.strips |= 1 << c;
                moving = true;
            }
        }
        let want = match (self.drag, self.hover) {
            (Some(Drag::Knob(c, k)), _) | (None, Some(Hit::Knob(c, k))) => Some((c, k)),
            _ => None,
        };
        let (kp, ks) = &mut self.kpress;
        if want.is_some() && (*kp == want || ks.x < 0.02) {
            *kp = want;
        }
        let g = if *kp == want {
            goal(self.drag.is_some(), true)
        } else {
            0.0
        };
        if ks.step(g, o, z, dt) {
            self.strips |= kp.map_or(0, |(c, _)| 1 << c);
            moving = true;
        }
        moving
    }

    /// Take the engine's peaks; shown levels fall about 20 dB per 300 ms.
    fn meter(&mut self) {
        self.dirty |= self.model.expire();
        let k = 0.1f32.powf(self.tick.elapsed().as_secs_f32() / 0.3);
        self.tick = Instant::now();
        for (c, l) in self.level.iter_mut().enumerate() {
            for (side, l) in l.iter_mut().enumerate() {
                let v = (*l * k).max(self.mix.take(mix::WINDOW, c, side));
                let v = if v < 0.001 { 0.0 } else { v };
                self.meters_dirty |= v != *l;
                *l = v;
            }
        }
        self.dirty |= self.mix.snapshot() != self.seen;
    }

    fn view(&self) -> ui::View<'_> {
        ui::View {
            g: self.geo,
            m: &self.model,
            s: self.mix,
            t: &self.theme,
            font: &self.font,
            scale: self.px,
            hover: self.hover,
            drag: self.drag,
            menu: self.menu,
            rec: self.rec,
            presets: self.presets,
            press: self.press.map(|p| p.x),
            kpress: (self.kpress.0, self.kpress.1.x),
        }
    }

    /// Nothing to draw: only ask to hear when the compositor shows the next frame.
    fn next_frame(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let surface = self.window.wl_surface();
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        surface.commit();
        self.frame_pending = true;
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        self.seen = self.mix.snapshot();
        let s = self.sc.get();
        let (w, h) = self.sc.px(self.tile.0, self.tile.1);
        self.px = s * self.zoom;
        let px = self.px;
        let len = (w * h * 4) as usize;
        let surface = self.window.wl_surface().clone();
        let mut damage = Vec::new();
        if self.dirty || self.base.len() != len {
            let mut base = std::mem::take(&mut self.base);
            base.resize(len, 0);
            let (uw, uh) = (w as usize, h as usize);
            let mut bg = std::mem::take(&mut self.bg);
            if bg.len() != len {
                bg.resize(len, 0);
                ui::background(
                    &mut draw::Canvas {
                        buf: &mut bg,
                        w: uw,
                        h: uh,
                    },
                    &self.view(),
                );
            }
            if self.reader.is_some() {
                ink::reader::record();
            }
            self.hits = ui::paint(
                &mut draw::Canvas {
                    buf: &mut base,
                    w: uw,
                    h: uh,
                },
                &self.view(),
                Some(&bg),
            );
            if let Some(r) = &mut self.reader {
                r.show(&self.hits, px, self.hover);
            }
            self.bg = bg;
            self.base = base;
            self.img.clone_from(&self.base);
            damage.push((0, 0, w, h));
        } else {
            // A moving fader or knob: repaint its strip over the bare panel in the
            // scratch canvas, then copy just the strip's area into the panel.
            let mut work = std::mem::take(&mut self.work);
            work.resize(len, 0);
            for c in (0..N).filter(|c| self.strips >> c & 1 != 0) {
                let r = self.geo.strip_rect(c);
                let (x0, y0) = ((r.0 * px) as usize, (r.1 * px) as usize);
                let (x1, y1) = (
                    (((r.0 + r.2) * px) as usize).min(w as usize),
                    (((r.1 + r.3) * px) as usize).min(h as usize),
                );
                let rows = |y: usize| (y * w as usize + x0) * 4..(y * w as usize + x1) * 4;
                for y in y0..y1 {
                    work[rows(y)].copy_from_slice(&self.bg[rows(y)]);
                }
                ui::strip_only(
                    &mut draw::Canvas {
                        buf: &mut work,
                        w: w as usize,
                        h: h as usize,
                    },
                    &self.view(),
                    c,
                );
                for y in y0..y1 {
                    self.base[rows(y)].copy_from_slice(&work[rows(y)]);
                    self.img[rows(y)].copy_from_slice(&work[rows(y)]);
                }
                damage.push((x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32));
            }
            self.work = work;
            // Restore the meter areas from the clean panel, then draw over them.
            for i in 0..N {
                let r = self.geo.meter_rect(i);
                let (x0, y0) = ((r.0 * px) as usize, (r.1 * px) as usize);
                let (x1, y1) = (
                    ((r.0 + r.2) * px).ceil() as usize + 1,
                    ((r.1 + r.3) * px).ceil() as usize + 1,
                );
                for y in y0..y1 {
                    let row = (y * w as usize + x0) * 4..(y * w as usize + x1) * 4;
                    self.img[row.clone()].copy_from_slice(&self.base[row]);
                }
                damage.push((x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32));
            }
        }
        // An open device list lies over the meters: they wait until it closes.
        if self.menu.is_none() {
            ui::meters(
                &mut draw::Canvas {
                    buf: &mut self.img,
                    w: w as usize,
                    h: h as usize,
                },
                &self.theme,
                &self.geo,
                px,
                &self.level,
            );
        }
        let Ok((buffer, buf)) = self.pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            eprintln!("fader: could not allocate a {w}x{h} buffer");
            return;
        };
        buf[..len].copy_from_slice(&self.img);
        self.dirty = false;
        self.strips = 0;
        self.meters_dirty = false;
        self.sc.set(&surface, self.tile.0, self.tile.1);
        for d in damage {
            surface.damage_buffer(d.0, d.1, d.2, d.3);
        }
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        self.frame_pending = true;
        if buffer.attach_to(&surface).is_ok() {
            surface.commit();
        }
        self.pool.shown(buffer);
    }

    fn set(&mut self, set: Set) {
        if let Err(e) = pa::apply(&mut self.pa, &self.model, set) {
            eprintln!("fader: {e}");
        }
    }

    fn param(&mut self, c: usize, k: usize, v: f32) {
        self.mix.param(c, k, v);
        // Only this strip changes; the engine's bytes are seen so they ask no repaint.
        self.strips |= 1 << c;
        self.seen = self.mix.snapshot();
        self.save = true;
    }

    fn flag(&mut self, c: usize, f: u32) {
        self.mix.toggle(c, f);
        self.dirty = true;
        self.save = true;
    }

    fn record(&mut self, b: usize) {
        match mix::record(b, !self.rec[b]) {
            Ok(()) => self.rec[b] ^= true,
            Err(e) => eprintln!("fader: recorder: {e}"),
        }
        self.dirty = true;
    }

    fn preset(&mut self, i: usize, save: bool) {
        if save {
            self.mix.save(&(i + 1).to_string());
            self.presets[i] = true;
        } else {
            self.save |= self.mix.preset(i);
        }
        self.dirty = true;
    }

    fn press(&mut self, button: u32) {
        let h = ui::hit(&self.hits, self.pos.0, self.pos.1);
        // An open device list takes the click: a device picks it, anything else closes it.
        if self.menu.take().is_some() {
            self.dirty = true;
            if let (BTN_LEFT, Some(Hit::Pick(d, i))) = (button, h)
                && let Some((pick, _)) = self.model.choices(d).into_iter().nth(i)
            {
                self.set(Set::Device(d, pick));
            }
            return;
        }
        let Some(h) = h else {
            return;
        };
        let (x, y) = self.pos;
        match (button, h) {
            (BTN_RIGHT, Hit::Fader(c) | Hit::Card(c)) => self.param(c, GAIN, 0.0),
            (BTN_RIGHT, Hit::Knob(c, k)) => self.param(c, k, 0.0),
            (BTN_RIGHT, Hit::Preset(i)) => self.preset(i, true),
            (BTN_LEFT, Hit::Preset(i)) => self.preset(i, false),
            (BTN_LEFT, Hit::Latency) => {
                self.mix.set_low_latency(!self.mix.low_latency());
                self.dirty = true;
            }
            (BTN_LEFT, Hit::Fader(c)) => {
                self.drag = Some(Drag::Fader(c));
                self.param(c, GAIN, self.geo.fader_value(c, y));
            }
            (BTN_LEFT, Hit::Knob(c, k)) => {
                self.drag = Some(Drag::Knob(c, k));
                self.param(c, k, self.geo.knob_value(c, k, x));
            }
            (BTN_LEFT, Hit::Device(c)) => {
                self.menu = Some(c);
                self.dirty = true;
            }
            (BTN_LEFT, Hit::Route(c, b)) => self.flag(c, mix::route(b)),
            (BTN_LEFT, Hit::Flag(c, f)) => self.flag(c, f),
            (BTN_LEFT, Hit::Rec(b)) => self.record(b),
            (BTN_LEFT, Hit::App(n)) => {
                // By the app's server index: the list can change mid-drag.
                self.drag = self
                    .model
                    .apps
                    .get(n)
                    .filter(|a| a.gone.is_none())
                    .map(|a| Drag::App(a.idx, x, y));
            }
            _ => {}
        }
    }

    fn key(&mut self, k: ink::keys::Key) {
        use ink::keys::{Key, centre, cycle};
        match (k, self.hover) {
            (Key::Esc, _) => {
                if self.menu.take().is_none() {
                    self.exit = true;
                }
                self.dirty = true;
            }
            (Key::Next | Key::Prev, h) => {
                let d = if k == Key::Next { 1 } else { -1 };
                self.hover = cycle(self.hits.iter().map(|x| x.1), h, d);
                self.dirty = true;
            }
            (Key::Left | Key::Right, Some(Hit::Fader(c) | Hit::Card(c))) => self.nudge(c, GAIN, k),
            (Key::Left | Key::Right, Some(Hit::Knob(c, p))) => self.nudge(c, p, k),
            (Key::Go, Some(h)) if !matches!(h, Hit::Fader(_) | Hit::Knob(..)) => {
                if let Some(r) = self.hits.iter().find(|x| x.1 == h) {
                    self.pos = centre(r.0);
                    self.press(BTN_LEFT);
                    self.release();
                }
            }
            _ => {}
        }
    }

    /// A twentieth of a parameter's range, down (Left) or up (Right).
    fn nudge(&mut self, c: usize, p: usize, k: ink::keys::Key) {
        let (lo, hi) = mix::range(p);
        let d = (hi - lo) / 20.0
            * if k == ink::keys::Key::Right {
                1.0
            } else {
                -1.0
            };
        self.param(c, p, self.mix.get(c, p) + d);
        self.dirty = true;
    }

    fn release(&mut self) {
        if let Some(Drag::App(idx, x, y)) = self.drag.take() {
            let to = match (self.geo.drop_strip(x, y), ui::hit(&self.hits, x, y)) {
                (Some(c), _) => Some(Some(c)),
                (_, Some(Hit::Tray | Hit::App(_))) => Some(None),
                _ => None,
            };
            if let (Some(to), Some(a)) = (to, self.model.apps.iter().find(|a| a.idx == idx))
                && a.strip != to
            {
                self.set(Set::App(idx, to));
            }
        }
        self.dirty = true;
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
        let (x, y) = self.pos;
        match self.drag {
            Some(Drag::Fader(c)) => self.param(c, GAIN, self.geo.fader_value(c, y)),
            Some(Drag::Knob(c, k)) => self.param(c, k, self.geo.knob_value(c, k, x)),
            Some(Drag::App(n, ..)) => {
                self.drag = Some(Drag::App(n, x, y));
                self.dirty = true;
            }
            None => {
                let h = ui::hit(&self.hits, x, y);
                if h != self.hover {
                    self.hover = h;
                    self.dirty = true;
                    let icon = match h {
                        None | Some(Hit::Card(_) | Hit::Tray) => CursorIcon::Default,
                        Some(Hit::Fader(_) | Hit::App(_)) => CursorIcon::Grab,
                        Some(Hit::Knob(..)) => CursorIcon::EwResize,
                        _ => CursorIcon::Pointer,
                    };
                    if let Some(p) = &self.pointer {
                        let _ = p.set_cursor(conn, icon);
                    }
                }
            }
        }
    }
}

/// The most a big window enlarges text and controls; past it the layout
/// just gets more room.
const MAX_ZOOM: f32 = 1.5;

/// Render the mixer with sample data to a PPM file, for checking the look.
/// A tile and scale to preview at: "WxH" or "WxH@S", logical pixels.
fn tile(a: &str) -> Option<(f32, f32, f32)> {
    let (size, s) = a.split_once('@').unwrap_or((a, "2"));
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, s.parse().ok()?))
}

fn preview(out: &str, at: Option<(f32, f32, f32)>) -> Res<()> {
    let mut m = Model {
        virt: [Some(1), Some(2), Some(3)],
        dev: [Some((0, 0)), None, None, Some((0, 10)), None, None],
        ..Default::default()
    };
    for (i, d) in [
        "Studio Mic USB",
        "Wireless Headphones",
        "HDMI / DisplayPort",
    ]
    .iter()
    .enumerate()
    {
        m.outs.push(pa::Dev {
            idx: 10 + i as u32,
            name: format!("out{i}"),
            desc: (*d).into(),
        });
    }
    m.pick[3] = pa::Pick::Dev("out0".into(), "Studio Mic USB".into());
    m.sub = [
        "Studio Mic USB",
        "No device",
        "No device",
        "2 apps",
        "1 app",
        "1 app",
        "Studio Mic USB",
        "HDMI / DisplayPort",
        "No device",
        "Agent OS Mic",
        "Agent OS B2",
        "Agent OS B3",
    ]
    .map(Into::into);
    for (n, (name, strip)) in [
        ("Starfall", Some(3)),
        ("Brave", Some(3)),
        ("Voice Chat", Some(4)),
        ("YouTube Music", Some(5)),
        ("Claude", None),
    ]
    .iter()
    .enumerate()
    {
        m.apps.push(pa::App {
            idx: n as u32,
            name: (*name).into(),
            strip: *strip,
            gone: None,
        });
    }
    // A sample mix in a private copy of the shared state.
    let sh: &Shared = Box::leak(Box::default());
    sh.load(&[]);
    for (c, g) in [
        -3.0, 0.0, -60.0, -6.0, -2.5, -14.0, 0.0, -8.0, 0.0, 0.0, -4.0, 0.0,
    ]
    .iter()
    .enumerate()
    {
        sh.set(c, GAIN, *g);
    }
    for (c, k, v) in [
        (0, mix::GATE, 0.4),
        (0, mix::COMP, 0.5),
        (0, mix::LOW, -4.0),
        (0, mix::HIGH, 3.0),
        (5, mix::PAN, -0.3),
        (6, mix::MID, 2.0),
    ] {
        sh.set(c, k, v);
    }
    sh.toggle(5, mix::MUTE);
    sh.toggle(3, mix::route(3));
    let (tw, th, s) = at.unwrap_or((ui::W, ui::H, 2.0));
    let (t, font) = (theme::Theme::load(), ink::font("").ok_or("no font")?);
    let (g, z) = ui::Geo::fit(tw, th, if at.is_some() { MAX_ZOOM } else { 1.0 });
    let (w, h) = ((tw * s).round() as usize, (th * s).round() as usize);
    let s = s * z;
    let mut buf = vec![0u8; w * h * 4];
    let mut c = draw::Canvas {
        buf: &mut buf,
        w,
        h,
    };
    let v = ui::View {
        g,
        m: &m,
        s: sh,
        t: &t,
        font: &font,
        scale: s,
        hover: Some(Hit::Pick(3, 3)),
        drag: None,
        menu: Some(6),
        rec: [false, false, false, true, false, false],
        presets: [true, true, false, false],
        press: std::array::from_fn(|i| (i == 3) as u8 as f32),
        kpress: (Some((4, mix::LOW)), 1.0),
    };
    ui::paint(&mut c, &v, None);
    let lv = [0.5, 0.0, 0.0, 0.9, 0.3, 0.0, 0.7, 0.2, 0.0, 0.45, 0.0, 0.0];
    ui::meters(&mut c, &t, &v.g, s, &lv.map(|v| [v, v * 0.85]));
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        // Composite over a dim wallpaper grey.
        for k in [2, 1, 0] {
            ppm.push((px[k] as u16 + 0x28 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
    }
    Ok(std::fs::write(out, ppm)?)
}

impl ink::scale::Scaled for Mixer {
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {
        self.dirty = true;
    }
}

impl CompositorHandler for Mixer {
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
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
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

impl OutputHandler for Mixer {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl WindowHandler for Mixer {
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
        // The mixer fills whatever tile it gets: text and controls grow with the
        // tile up to MAX_ZOOM, a narrow tile stacks outputs under inputs to keep
        // them large, and the layout takes the rest (wider strips, longer
        // faders). Floating, it opens at the smallest layout.
        let tile = |v: Option<std::num::NonZeroU32>, d: f32| v.map_or(d as i32, |v| v.get() as i32);
        let (tw, th) = (tile(c.new_size.0, ui::W), tile(c.new_size.1, ui::H));
        self.tile = (tw, th);
        (self.geo, self.zoom) = ui::Geo::fit(tw as f32, th as f32, MAX_ZOOM * ink::a11y::text());
        self.configured = true;
        self.dirty = true;
        self.frame_pending = false;
    }
}

impl SeatHandler for Mixer {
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

/// Raw keyboard without xkbcommon ([`ink::keys`]): Esc closes an open device
/// list, else the mixer; Tab and the arrows move between controls, Enter or Space
/// presses, Left and Right move a fader or knob.
struct Keys;

impl Dispatch2<wl_keyboard::WlKeyboard, Mixer> for Keys {
    fn event(
        &self,
        mx: &mut Mixer,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<Mixer>,
    ) {
        // The keymap fd is closed when the event drops.
        match ev {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                mx.shift = ink::keys::shift(mods_depressed)
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if let Some(k) = ink::keys::key(key, mx.shift) {
                    mx.key(k);
                }
            }
            wl_keyboard::Event::Enter { .. } | wl_keyboard::Event::Leave { .. } => {
                let on = matches!(ev, wl_keyboard::Event::Enter { .. });
                if let Some(r) = &mut mx.reader {
                    r.focus(on);
                }
            }
            _ => {}
        }
    }
}

impl PointerHandler for Mixer {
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
                PointerEventKind::Press { button, .. } => self.press(button),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.release(),
                PointerEventKind::Axis { vertical, .. } => {
                    let steps = if vertical.discrete != 0 {
                        vertical.discrete as f32
                    } else {
                        (vertical.absolute / 15.0) as f32
                    };
                    let step = match ui::hit(&self.hits, self.pos.0, self.pos.1) {
                        Some(Hit::Fader(c) | Hit::Card(c)) => Some((c, GAIN, 0.5)),
                        Some(Hit::Knob(c, k)) => {
                            Some((c, k, (mix::range(k).1 - mix::range(k).0) / 48.0))
                        }
                        _ => None,
                    };
                    if let Some((c, k, d)) = step
                        && steps != 0.0
                    {
                        self.param(c, k, self.mix.get(c, k) - steps * d);
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for Mixer {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Mixer {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Mixer);
smithay_client_toolkit::delegate_dispatch2!(Mixer);
