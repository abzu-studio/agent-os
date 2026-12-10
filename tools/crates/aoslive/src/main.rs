//! `aoslive`: floating live activities for Agent OS.
//!
//! Square cards that show what is playing (the SoundCloud client or any
//! MPRIS player, and a phone streaming over Bluetooth), with controls on
//! hover. Drag them anywhere; the spot is remembered. They hide while the
//! focused window is fullscreen.
//!
//! One single-threaded process blocked in poll(2). With nothing playing it
//! holds only its two D-Bus sockets: no Wayland connection, no font, no
//! timer. The cards (and the Hyprland socket) exist only while there is an
//! activity, and the surface only while no window is fullscreen.

mod art;
mod draw;
mod hypr;
mod media;
mod theme;
mod ui;

use std::process::{Command, ExitCode};
use std::time::Instant;

use ab_glyph::FontVec;
use aosblue::dbus::Bus;
use media::{Media, Player, Src};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay_client_toolkit::reexports::protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;
use smithay_client_toolkit::reexports::client::{
    Connection, EventQueue, Proxy, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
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
            BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec,
            ThemedPointer,
        },
        relative_pointer::{RelativeMotionEvent, RelativePointerHandler, RelativePointerState},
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

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: aoslive [play-pause | next | previous | --status | --preview FILE.ppm [ART] | --version]

Agent OS live activities: what is playing, as cards you can drag anywhere.
  play-pause, next, previous
                   control the player that last started (media keys)
  --status         list the players it sees, then exit
  --preview FILE [ART]
                   render sample cards to a PPM image (no Wayland needed),
                   the first with ART (a PNG or JPEG) as its cover
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some(c @ ("--status" | "play-pause" | "next" | "previous")) => status(c),
        Some("--preview") => {
            let out = args.next().unwrap_or_else(|| "aoslive.ppm".into());
            preview(&out, args.next())
        }
        Some("-V" | "--version") => {
            println!("aoslive {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("aoslive: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where the cards sit: margins from the top-right corner, in logical px.
fn pos_file() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(
            || std::path::Path::new(&home).join(".local/state"),
            Into::into,
        )
        .join("aoslive/pos")
}

fn load_pos() -> (i32, i32) {
    std::fs::read_to_string(pos_file())
        .ok()
        .and_then(|s| {
            let mut n = s.split_whitespace().map(str::parse);
            Some((n.next()?.ok()?, n.next()?.ok()?))
        })
        .unwrap_or((12, 12))
}

fn run() -> Res<()> {
    let mut media = Media::default();
    let mut session = Bus::session().ok();
    let mut system = Bus::system().ok();
    if let Some(b) = session.as_mut() {
        media.start_session(b)?;
    }
    if let Some(b) = system.as_mut() {
        let _ = media.start_system(b);
    }
    if session.is_none() && system.is_none() {
        return Err("no D-Bus session or system bus".into());
    }
    let mut hypr: Option<hypr::Hypr> = None;
    let mut full = false;
    let mut ui: Option<(EventQueue<App>, App)> = None;
    let mut font_path: Option<String> = None;
    let mut arts = art::Arts::new()?;
    let watch = aosglass::ThemeWatch::new()?;

    loop {
        let now = Instant::now();
        let shown = media.shown(now);
        let want = !shown.is_empty();
        // Hyprland is only asked about fullscreen while there is something
        // to show; the surface exists only when it may be seen.
        if want && hypr.is_none() {
            hypr = hypr::Hypr::connect();
            full = hypr.as_ref().is_some_and(hypr::Hypr::fullscreen);
        } else if !want {
            hypr = None;
        }
        if want && !full && ui.is_none() {
            match App::open(font_path.get_or_insert_with(find_font)) {
                Ok(u) => ui = Some(u),
                Err(e) => eprintln!("aoslive: {e}"),
            }
        } else if (!want || full || ui.as_ref().is_some_and(|u| u.1.closed)) && ui.is_some() {
            ui = None;
        }

        if let Some((q, app)) = ui.as_mut() {
            q.dispatch_pending(app)?;
            // One commit per batch of motion, not one per event.
            if std::mem::take(&mut app.moved) {
                app.layer.commit();
            }
            for (i, c) in app.cmds.drain(..) {
                if let Some(p) = shown.get(i) {
                    media.command(session.as_mut(), system.as_mut(), p, c);
                }
            }
            arts.want(shown.iter().map(|p| p.art.as_str()));
            app.draw(&shown, now, &arts);
            q.flush()?;
        }
        let wait = if ui.is_some() {
            media.deadline(now)
        } else {
            None
        };
        drop(shown);

        let guard = match ui.as_ref() {
            Some((q, _)) => match q.prepare_read() {
                Some(g) => Some(g),
                None => continue,
            },
            None => None,
        };
        let (rs, ry, rh, rw, ra, th) = {
            let wl_fd = guard.as_ref().map(|g| g.connection_fd());
            let mut fds = Vec::with_capacity(6);
            let mut idx = [usize::MAX; 4];
            fds.push(PollFd::new(&arts.wake, PollFlags::IN));
            fds.push(PollFd::new(&watch, PollFlags::IN));
            if let Some(b) = &session {
                idx[0] = fds.len();
                fds.push(PollFd::new(b, PollFlags::IN));
            }
            if let Some(b) = &system {
                idx[1] = fds.len();
                fds.push(PollFd::new(b, PollFlags::IN));
            }
            if let Some(h) = &hypr {
                idx[2] = fds.len();
                fds.push(PollFd::new(h, PollFlags::IN));
            }
            if let Some(fd) = &wl_fd {
                idx[3] = fds.len();
                fds.push(PollFd::new(fd, PollFlags::IN));
            }
            let ts = wait.map(|d| Timespec {
                tv_sec: d.as_secs() as _,
                tv_nsec: d.subsec_nanos().max(1_000_000) as _,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(idx[0]), r(idx[1]), r(idx[2]), r(idx[3]), r(0), r(1))
        };
        if th
            && watch.fired()
            && let Some((_, a)) = ui.as_mut()
        {
            a.theme = theme::Theme::load();
            a.dirty = true;
        }
        if let Some(g) = guard {
            if rw {
                if let Err(e) = g.read() {
                    use smithay_client_toolkit::reexports::client::backend::WaylandError;
                    if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock)
                    {
                        // The compositor went away; try again on the next activity.
                        eprintln!("aoslive: wayland: {e}");
                        ui = None;
                    }
                }
            } else {
                drop(g);
            }
        }
        let mut changed = ra && arts.collect();
        for (ready, bus, src) in [(rs, &mut session, Src::Mpris), (ry, &mut system, Src::Bt)] {
            if !ready {
                continue;
            }
            let Some(b) = bus.as_mut() else { continue };
            match b.read() {
                Ok(msgs) => {
                    for m in msgs {
                        changed |= media.handle(src, b, &m);
                    }
                }
                Err(_) if src == Src::Mpris => return Err("session bus closed".into()),
                Err(_) => {
                    // bluetoothd's bus went away (system bus restart): drop BT.
                    *bus = None;
                    media.players.retain(|p| p.src != Src::Bt);
                    changed = true;
                }
            }
        }
        if rh {
            match hypr.as_mut().map(hypr::Hypr::read) {
                Some(Some(true)) => full = hypr.as_ref().is_some_and(hypr::Hypr::fullscreen),
                Some(None) => (hypr, full) = (None, false),
                _ => {}
            }
        }
        if let Some((_, app)) = ui.as_mut() {
            // Redraw on news, and on the timer for the progress bar.
            app.dirty |= changed || wait.is_some_and(|w| now.elapsed() >= w);
        }
    }
}

/// Load every player (half a second at most), then list them or send a
/// command to the one that most recently started playing.
fn status(cmd: &str) -> Res<()> {
    let mut media = Media::default();
    let mut buses: Vec<(Src, Bus)> = Vec::new();
    for (src, bus) in [(Src::Mpris, Bus::session()), (Src::Bt, Bus::system())] {
        if let Ok(mut b) = bus {
            let _ = match src {
                Src::Mpris => media.start_session(&mut b),
                Src::Bt => media.start_system(&mut b),
            };
            buses.push((src, b));
        }
    }
    let end = Instant::now() + std::time::Duration::from_millis(500);
    while !media.settled() && Instant::now() < end {
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: 20_000_000,
        };
        let mut fds: Vec<_> = buses
            .iter()
            .map(|b| PollFd::new(&b.1, PollFlags::IN))
            .collect();
        let _ = poll(&mut fds, Some(&ts));
        drop(fds);
        for (src, b) in &mut buses {
            for m in b.read().unwrap_or_default() {
                media.handle(*src, b, &m);
            }
        }
    }
    let now = Instant::now();
    let c = match cmd {
        "play-pause" => media::Cmd::Toggle,
        "next" => media::Cmd::Next,
        "previous" => media::Cmd::Prev,
        _ => media::Cmd::Prev,
    };
    if cmd != "--status" {
        let top = media.top(now);
        let p = top.ok_or("nothing is playing")?;
        let (mut s, mut y) = (None, None);
        for (src, b) in buses {
            *if src == Src::Mpris { &mut s } else { &mut y } = Some(b);
        }
        media.command(s.as_mut(), y.as_mut(), p, c);
        return Ok(());
    }
    for p in &media.players {
        println!(
            "{:?} {} [{}] {} - {} ({}s/{}s){}",
            p.src,
            p.source,
            if p.playing { "playing" } else { "paused" },
            p.title,
            p.artist,
            p.position(now) / 1_000_000,
            p.len / 1_000_000,
            if p.shown(now) { " shown" } else { "" }
        );
    }
    Ok(())
}

fn find_font() -> String {
    let fc = Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:medium"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    [
        fc.as_str(),
        "/usr/share/fonts/noto/NotoSans-Medium.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ]
    .into_iter()
    .find(|p| !p.is_empty() && std::path::Path::new(p).exists())
    .unwrap_or_default()
    .into()
}

fn load_font(path: &str) -> Res<FontVec> {
    Ok(FontVec::try_from_vec(std::fs::read(path)?).map_err(|_| "bad font file")?)
}

/// A drag follows relative pointer motion, not surface-local positions:
/// those shift as the surface moves, and events already in flight when it
/// moves would count the same motion twice, making the cards jitter.
struct Grab {
    rel: ZwpRelativePointerV1,
    /// The cursor, in output coordinates, kept on the output like it.
    at: (f64, f64),
    /// Where the pointer grabbed the surface, surface-local.
    off: (f64, f64),
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    pointer: Option<ThemedPointer>,
    relative: RelativePointerState,
    conn: Connection,

    theme: theme::Theme,
    font: FontVec,
    scale: i32,
    /// Cards on screen, which sets the surface height.
    n: usize,
    configured: bool,
    dirty: bool,
    hits: Vec<(ui::Rect, ui::Hit)>,
    /// Pointer over the surface, surface-local.
    pointer_at: Option<(f32, f32)>,
    hover: Option<ui::Hit>,
    grab: Option<Grab>,
    /// Margins from the top and right edges.
    margin: (i32, i32),
    /// Margins changed since the last commit.
    moved: bool,
    cmds: Vec<(usize, media::Cmd)>,
    closed: bool,
}

impl App {
    fn open(font: &str) -> Res<(EventQueue<App>, App)> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init(&conn)?;
        let qh = queue.handle();
        let compositor = CompositorState::bind(&globals, &qh)?;
        let shm = Shm::bind(&globals, &qh)?;
        let surface = compositor.create_surface(&qh);
        // Top, not overlay: below fullscreen windows even before we hide.
        let layer = LayerShell::bind(&globals, &qh)?.create_layer_surface(
            &qh,
            surface,
            Layer::Top,
            Some("aoslive"),
            None,
        );
        let margin = load_pos();
        layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
        // Margins from the output's edges, not from below the bar's exclusive
        // zone, so a drag maps the cursor 1:1 and clamps to the real screen.
        layer.set_exclusive_zone(-1);
        layer.set_margin(margin.0, margin.1, 0, 0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(ui::W as u32, ui::H as u32);
        layer.commit();
        let app = App {
            registry: RegistryState::new(&globals),
            seat: SeatState::new(&globals, &qh),
            output: OutputState::new(&globals, &qh),
            pool: SlotPool::new((ui::W * ui::height(3) * 4.0 * 4.0) as usize, &shm)?,
            compositor,
            shm,
            layer,
            pointer: None,
            relative: RelativePointerState::bind(&globals, &qh),
            conn,
            theme: theme::Theme::load(),
            font: load_font(font)?,
            scale: 1,
            n: 1,
            configured: false,
            dirty: true,
            hits: Vec::new(),
            pointer_at: None,
            hover: None,
            grab: None,
            margin,
            moved: false,
            cmds: Vec::new(),
            closed: false,
        };
        Ok((queue, app))
    }

    fn draw(&mut self, shown: &[&Player], now: Instant, arts: &art::Arts) {
        if !self.configured || !self.dirty {
            return;
        }
        if shown.len() != self.n {
            self.n = shown.len();
            self.layer.set_size(ui::W as u32, ui::height(self.n) as u32);
            self.layer.commit();
            self.configured = false;
            return;
        }
        let s = self.scale.max(1);
        let (w, h) = (ui::W as i32 * s, ui::height(self.n) as i32 * s);
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            return;
        };
        let v = ui::View {
            players: shown,
            now,
            t: &self.theme,
            font: &self.font,
            scale: s as f32,
            pointer: self.pointer_at.filter(|_| self.grab.is_none()),
            arts,
        };
        self.hits = ui::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        self.dirty = false;
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }

    fn output_size(&self) -> (f64, f64) {
        self.output
            .outputs()
            .find_map(|o| self.output.info(&o)?.logical_size)
            .map_or((f64::MAX, f64::MAX), |(w, h)| (w.into(), h.into()))
    }

    /// Start a drag at surface-local (x, y).
    fn grab(&mut self, qh: &QueueHandle<Self>, x: f64, y: f64) {
        let Some(p) = &self.pointer else { return };
        let Ok(rel) = self.relative.get_relative_pointer(p.pointer(), qh) else {
            return;
        };
        let ow = self.output_size().0;
        let left = ow - f64::from(ui::W) - f64::from(self.margin.1);
        let at = (left + x, f64::from(self.margin.0) + y);
        self.grab = Some(Grab {
            rel,
            at,
            off: (x, y),
        });
        self.dirty = true;
        self.cursor(CursorIcon::Grabbing);
    }

    /// End a drag, remembering the spot.
    fn drop_grab(&mut self) -> bool {
        let Some(g) = self.grab.take() else {
            return false;
        };
        g.rel.destroy();
        self.save();
        true
    }

    /// Follow the cursor by `d`, the surface kept on screen.
    fn drag(&mut self, d: (f64, f64)) {
        let (ow, oh) = self.output_size();
        let (w, h) = (f64::from(ui::W), f64::from(ui::height(self.n)));
        let Some(g) = &mut self.grab else { return };
        g.at = ((g.at.0 + d.0).clamp(0.0, ow), (g.at.1 + d.1).clamp(0.0, oh));
        let left = (g.at.0 - g.off.0).clamp(0.0, (ow - w).max(0.0));
        let top = (g.at.1 - g.off.1).clamp(0.0, (oh - h).max(0.0));
        let m = (top.round() as i32, (ow - w - left).round() as i32);
        if m != self.margin {
            self.margin = m;
            self.layer.set_margin(m.0, m.1, 0, 0);
            self.moved = true;
        }
    }

    fn save(&self) {
        let p = pos_file();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, format!("{} {}\n", self.margin.0, self.margin.1));
    }

    fn cursor(&self, icon: CursorIcon) {
        if let Some(p) = &self.pointer {
            let _ = p.set_cursor(&self.conn, icon);
        }
    }
}

/// Render sample cards to a PPM file, for checking the look.
fn preview(out: &str, art: Option<String>) -> Res<()> {
    let now = Instant::now();
    let p = |src, source: &str, title: &str, artist: &str, playing, pos: u64, len: u64| Player {
        src,
        id: String::new(),
        source: source.into(),
        title: title.into(),
        artist: artist.into(),
        playing,
        len: len * 1_000_000,
        pos: pos * 1_000_000,
        at: now,
        since: now,
        music: src == Src::Mpris,
        art: String::new(),
    };
    let a = p(
        Src::Mpris,
        "YouTube Music",
        "Midnight Drive (Extended Mix)",
        "Kaytranada, Sango",
        true,
        84,
        247,
    );
    let b = p(
        Src::Bt,
        "J's iPhone",
        "Pink + White",
        "Frank Ocean",
        false,
        61,
        184,
    );
    let mut a = a;
    let mut arts = art::Arts::new()?;
    if let Some(f) = art {
        a.art = f.clone();
        let img = art::decode(&std::fs::read(&f)?).ok_or("could not decode the art")?;
        arts.got.insert(f, Some(img));
    }
    let shown = [&a, &b];
    let (t, s) = (theme::Theme::load(), 2.0);
    let font = load_font(&find_font())?;
    let (w, h) = ((ui::W * s) as usize, (ui::height(2) * s) as usize);
    let mut buf = vec![0u8; w * h * 4];
    let v = ui::View {
        players: &shown,
        now,
        t: &t,
        font: &font,
        scale: s,
        pointer: Some((ui::W - 30.0, ui::H + ui::GAP + 30.0)),
        arts: &arts,
    };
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
            ppm.push((px[k] as u16 + 0x60 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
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

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        // Its output went away: reopen on the next loop.
        self.closed = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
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
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            if ev.surface.id() != self.layer.wl_surface().id() {
                continue;
            }
            let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if self.grab.is_some() {
                        continue;
                    }
                    let h = ui::hit(&self.hits, x, y);
                    // Controls appear per card, so redraw when the card under
                    // the pointer or the button under it changes.
                    let card =
                        |p: Option<(f32, f32)>| p.map(|p| (p.1 / (ui::H + ui::GAP)) as usize);
                    if h != self.hover || card(self.pointer_at) != card(Some((x, y))) {
                        self.dirty = true;
                        self.cursor(if h.is_some() {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Grab
                        });
                    }
                    self.hover = h;
                    self.pointer_at = Some((x, y));
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_at = None;
                    self.hover = None;
                    self.dirty = true;
                    self.drop_grab();
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => match ui::hit(&self.hits, x, y) {
                    Some(h) => self.cmds.push(h.split()),
                    None => self.grab(qh, ev.position.0, ev.position.1),
                },
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } if self.drop_grab() => {
                    self.dirty = true;
                    self.cursor(CursorIcon::Grab);
                }
                _ => {}
            }
        }
    }
}

impl RelativePointerHandler for App {
    fn relative_pointer_motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpRelativePointerV1,
        _: &wl_pointer::WlPointer,
        ev: RelativeMotionEvent,
    ) {
        self.drag(ev.delta);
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
