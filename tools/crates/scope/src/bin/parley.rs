//! `parley`: the voice module. A tiled window on the modules workspace
//! (Super+`) showing what voice is doing and the conversation so far, with
//! its settings: voice, which Claude, spoken or text replies.
//!
//! Reads the daemon's record in `$XDG_RUNTIME_DIR/scope/` and sleeps in
//! poll(2) on inotify until it changes: no timers, nothing sampled.

#[allow(dead_code)]
#[path = "../conf.rs"]
mod conf;
use ink::draw;

use ab_glyph::FontVec;
use conf::Conf;
use draw::{Canvas, Rgba, text_width};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::inotify;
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
use std::process::{Command, ExitCode, Stdio};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Design width; a wider tile zooms everything up to MAX_ZOOM, then rows widen.
const W: f32 = 440.0;
const MAX_ZOOM: f32 = 1.5;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Voice(usize),
    Model(usize),
    Speak(bool),
}

struct Theme {
    accent: Rgba,
    bg: Rgba,
    text: Rgba,
    dim: Rgba,
    red: Rgba,
}

fn theme() -> Theme {
    let t = ink::theme::Theme::load();
    let c = |v| Rgba::hex(v, 1.0);
    Theme {
        accent: c(t.accent),
        bg: c(t.bg),
        text: c(t.text),
        dim: c(t.dim),
        red: c(t.red),
    }
}

fn main() -> ExitCode {
    ink::log_panics("parley");
    match std::env::args().nth(1).as_deref() {
        None => run().map_or_else(
            |e| {
                eprintln!("parley: {e}");
                ExitCode::FAILURE
            },
            |()| ExitCode::SUCCESS,
        ),
        Some("--preview") => {
            let font = ink::font("").expect("font");
            let (w, h) = (660usize, 900usize);
            let mut buf = vec![0u8; w * h * 4];
            let log = "you\tturn the volume down to forty and move brave to three\nact\tvolume · output 40\nact\twindow · move brave 3\nsay\tDone, volume's at forty and Brave is on workspace three.\nyou\twhat's using my CPU\nact\tsystem\nsay\tMostly Starfall, around forty percent, the rest is quiet.";
            paint(
                &mut Canvas {
                    buf: &mut buf,
                    w,
                    h,
                },
                &theme(),
                &font,
                &Conf::load(),
                "listening",
                log,
                None,
                1.5,
            );
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            ppm.extend(
                buf.as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[2], p[1], p[0]]),
            );
            std::fs::write(std::env::args().nth(2).unwrap_or("parley.ppm".into()), ppm)
                .map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS)
        }
        Some(_) => {
            println!(
                "usage: parley [--preview FILE.ppm]\n\nAgent OS voice module: the conversation and voice settings."
            );
            ExitCode::SUCCESS
        }
    }
}

/// Lay out and draw the panel at `z` device pixels per design unit; returns
/// the buttons (device-pixel rects).
#[allow(clippy::too_many_arguments)]
fn paint(
    c: &mut Canvas,
    t: &Theme,
    font: &FontVec,
    cf: &Conf,
    state: &str,
    log: &str,
    hover: Option<Hit>,
    z: f32,
) -> Vec<((f32, f32, f32, f32), Hit)> {
    let (w, h) = (c.w as f32, c.h as f32);
    let pad = 22.0 * z;
    c.sheet(Rgba(t.bg.0, t.bg.1, t.bg.2, 1.0), t.dim, z);
    let mut hits = Vec::new();
    let phase = state;
    let live = !phase.is_empty() && phase != "idle";

    // Header: name and what it's doing.
    let mut y = pad + 14.0 * z;
    c.text(font, 22.0 * z, pad, y, "Scope", t.text);
    let st = if phase.is_empty() { "asleep" } else { phase };
    let sw = text_width(font, 14.0 * z, st);
    let col = if phase == "error" {
        t.red
    } else if live {
        t.accent
    } else {
        t.dim
    };
    c.rect(w - pad - sw - 16.0 * z, y - 4.0 * z, 8.0 * z, 8.0 * z, col);
    c.text(font, 14.0 * z, w - pad - sw, y, st, col);
    y += 28.0 * z;
    c.text(
        font,
        14.0 * z,
        pad,
        y,
        "Hold Super+Space to talk, or tap twice",
        t.dim,
    );

    // Settings: a label and a row of square buttons per setting; the chosen one
    // solid accent, the one under the pointer ticked.
    y += 38.0 * z;
    let label_w = 86.0 * z;
    let bh = 32.0 * z;
    let mut row = |c: &mut Canvas, y: &mut f32, label: &str, opts: &[(&str, bool, Hit)]| {
        c.text(font, 13.0 * z, pad, *y + bh / 2.0, label, t.dim);
        let x0 = pad + label_w;
        let per = 3usize.min(opts.len());
        let gap = 6.0 * z;
        let bw = (w - pad - x0 - gap * (per - 1) as f32) / per as f32;
        for (i, (name, on, hit)) in opts.iter().enumerate() {
            let (bx, by) = (
                x0 + (i % per) as f32 * (bw + gap),
                *y + (i / per) as f32 * (bh + gap),
            );
            let hov = hover == Some(*hit);
            let fill = if *on {
                t.accent
            } else {
                Rgba(t.text.0, t.text.1, t.text.2, 0.06)
            };
            let tick = hov.then_some(if *on { t.text } else { t.accent });
            c.button((bx, by, bw, bh), fill, hov as u8 as f32, tick);
            let tw = text_width(font, 14.0 * z, name);
            c.text(
                font,
                14.0 * z,
                bx + (bw - tw) / 2.0,
                by + bh / 2.0,
                name,
                if *on {
                    t.bg
                } else if hov {
                    t.text
                } else {
                    t.dim
                },
            );
            hits.push(((bx, by, bw, bh), *hit));
        }
        *y += opts.len().div_ceil(per) as f32 * (bh + gap) + 8.0 * z;
    };
    let voices: Vec<_> = conf::VOICES
        .iter()
        .enumerate()
        .map(|(i, v)| (v.0, cf.voice == v.1, Hit::Voice(i)))
        .collect();
    row(c, &mut y, "Scope", &voices);
    let models: Vec<_> = ["Haiku", "Sonnet", "Opus"]
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, cf.model == conf::MODELS[i], Hit::Model(i)))
        .collect();
    row(c, &mut y, "Claude", &models);
    row(
        c,
        &mut y,
        "Replies",
        &[
            ("Spoken", cf.speak, Hit::Speak(true)),
            ("Text", !cf.speak, Hit::Speak(false)),
        ],
    );

    // Conversation: newest at the bottom, as much as fits.
    y += 10.0 * z;
    c.rect(
        pad,
        y,
        w - 2.0 * pad,
        1.0 * z.max(1.0),
        Rgba(t.dim.0, t.dim.1, t.dim.2, 0.25),
    );
    let top = y + 12.0 * z;
    let size = 15.0 * z;
    let line = size * 1.4;
    let mut by = h - pad;
    let tag_w = 64.0 * z;
    for l in log.lines().rev() {
        let (kind, text) = l.split_once('\t').unwrap_or(("say", l));
        let (tag, col, tcol) = match kind {
            "you" => ("You", t.dim, t.text),
            "act" => ("Did", t.accent, t.dim),
            "err" => ("Error", t.red, t.dim),
            "show" => ("Drew", t.accent, t.text),
            _ => ("Claude", t.accent, t.text),
        };
        let lines = wrap(font, size, text, w - 2.0 * pad - tag_w);
        let need = lines.len() as f32 * line + if kind == "you" { 10.0 * z } else { 2.0 * z };
        if by - need < top {
            break;
        }
        by -= need;
        c.text(font, 12.0 * z, pad, by + line / 2.0, tag, col);
        for (i, s) in lines.iter().enumerate() {
            c.text(
                font,
                size,
                pad + tag_w,
                by + line / 2.0 + i as f32 * line,
                s,
                tcol,
            );
        }
    }
    if log.is_empty() {
        c.text(font, size, pad, top + line, "Nothing said yet.", t.dim);
    }
    hits
}

fn wrap(font: &FontVec, size: f32, t: &str, max: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in t.split_whitespace() {
        match out.last_mut() {
            Some(l) if text_width(font, size, &format!("{l} {word}")) <= max => {
                l.push(' ');
                l.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    out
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
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Shift held (Shift+Tab steps back).
    shift: bool,
    font: FontVec,
    theme: Theme,
    conf: Conf,
    state: String,
    log: String,
    hits: Vec<((f32, f32, f32, f32), Hit)>,
    hover: Option<Hit>,
    /// The screen reader's view (module a11y, screen reader on).
    reader: Option<ink::reader::Reader>,
    pos: (f32, f32),
    sc: ink::scale::Scale,
    configured: bool,
    dirty: bool,
    exit: bool,
}

impl App {
    fn reload(&mut self) {
        let d = conf::run_dir();
        self.state = std::fs::read_to_string(d.join("state")).unwrap_or_default();
        // The last 60 lines are plenty for a tile.
        let log = std::fs::read_to_string(d.join("log")).unwrap_or_default();
        let n = log.lines().count();
        self.log = log
            .lines()
            .skip(n.saturating_sub(60))
            .collect::<Vec<_>>()
            .join("\n");
        self.dirty = true;
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let s = self.sc.get();
        let (tw, th) = self.tile.unwrap_or((W as i32, 760));
        let z = (tw as f32 / W).clamp(1.0, MAX_ZOOM * ink::a11y::text()) * s;
        let (w, h) = self.sc.px(tw, th);
        let Ok((buffer, buf)) = self.pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            return;
        };
        if self.reader.is_some() {
            ink::reader::record();
        }
        self.hits = paint(
            &mut Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &self.theme,
            &self.font,
            &self.conf,
            &self.state,
            &self.log,
            self.hover,
            z,
        );
        if let Some(r) = &mut self.reader {
            r.show(&self.hits, 1.0, self.hover);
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

    fn hit(&self) -> Option<Hit> {
        let (x, y) = (self.pos.0 * self.sc.get(), self.pos.1 * self.sc.get());
        self.hits
            .iter()
            .find(|(r, _)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
            .map(|h| h.1)
    }

    fn key(&mut self, k: ink::keys::Key) {
        use ink::keys::{Key, centre, cycle};
        match k {
            Key::Esc => self.exit = true,
            Key::Next | Key::Prev => {
                let d = if k == Key::Next { 1 } else { -1 };
                self.hover = cycle(self.hits.iter().map(|x| x.1), self.hover, d);
                self.dirty = true;
            }
            Key::Go => {
                // Hits are in buffer pixels; the pointer is in surface pixels.
                if let Some(r) = self.hits.iter().find(|x| Some(x.1) == self.hover) {
                    let (x, y) = centre(r.0);
                    let s = self.sc.get();
                    self.pos = (x / s, y / s);
                    self.press();
                }
            }
            Key::Left | Key::Right => {}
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

    fn press(&mut self) {
        let Some(h) = self.hit() else { return };
        match h {
            Hit::Voice(i) => {
                self.conf.voice = conf::VOICES[i].1.into();
                let _ = self.conf.save();
                // A short sample in the new voice, through the mixer.
                let _ = Command::new(
                    std::env::current_exe()
                        .unwrap_or_default()
                        .with_file_name("scope"),
                )
                .args([
                    "speak",
                    &format!(
                        "Hey. This is my {} voice.",
                        conf::VOICES[i].0.to_lowercase()
                    ),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            }
            Hit::Model(i) => self.conf.model = conf::MODELS[i].into(),
            Hit::Speak(on) => self.conf.speak = on,
        }
        let _ = self.conf.save();
        self.dirty = true;
    }
}

fn run() -> Res<()> {
    let d = conf::run_dir();
    std::fs::create_dir_all(&d)?;
    let ino = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
    inotify::add_watch(
        &ino,
        &d,
        inotify::WatchFlags::CLOSE_WRITE
            | inotify::WatchFlags::MODIFY
            | inotify::WatchFlags::CREATE,
    )?;
    // ~/.config/agent-os: scripts/theme relinks `theme` there on a switch.
    let cfg = std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
        .join(".config/agent-os");
    let _ = inotify::add_watch(
        &ino,
        cfg,
        inotify::WatchFlags::CREATE | inotify::WatchFlags::MOVED_TO,
    );

    let conn = Connection::connect_to_env()?;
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
    window.set_app_id("parley");
    window.set_title("Scope");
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
        pointer: None,
        keyboard: None,
        shift: false,
        font: ink::font("").ok_or("no font found")?,
        theme: theme(),
        conf: Conf::load(),
        state: String::new(),
        log: String::new(),
        hits: Vec::new(),
        hover: None,
        reader: ink::reader::Reader::new("Scope"),
        pos: (0.0, 0.0),
        sc,
        configured: false,
        dirty: true,
        exit: false,
    };
    app.reload();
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
        let (wl, changed, rd) = {
            let fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&ino, PollFlags::IN),
            ];
            if let Some(r) = &app.reader {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
            }
            match poll(&mut fds, app.pool.wait(None).as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(0), r(1), r(2))
        };
        if rd {
            app.ask();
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
        if changed {
            let mut buf = [0u8; 4096];
            while rustix::io::read(&ino, &mut buf).is_ok_and(|n| n > 0) {}
            app.theme = theme();
            ink::reader::sync(&mut app.reader, "Scope");
            app.reload();
        }
    }
    Ok(())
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
/// arrows move between controls, Enter or Space presses.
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
            self.pos = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let h = self.hit();
                    if h != self.hover {
                        self.hover = h;
                        self.dirty = true;
                        if let Some(p) = &self.pointer {
                            let _ = p.set_cursor(
                                conn,
                                if h.is_some() {
                                    CursorIcon::Pointer
                                } else {
                                    CursorIcon::Default
                                },
                            );
                        }
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.hover = None;
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(),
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
