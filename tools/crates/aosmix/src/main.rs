//! `aosmix`: the Agent OS mixer.
//!
//! A centred layer-shell panel over the desktop, opened on demand and closed
//! with Esc or its close button. Single-threaded: it blocks in poll(2) on the
//! Wayland socket and a PulseAudio connection (devices and apps). The mix
//! itself and the meters live in shared memory with the engine (`aosmix::mix`).
//! Meters repaint only their own rectangles, at most 30 times a second.

mod draw;
mod pa;
mod theme;
mod ui;

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const METER_FRAME: Duration = Duration::from_millis(33);

use ab_glyph::FontVec;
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
            BTN_LEFT, BTN_RIGHT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use aosmix::mix::{self, BUS, GAIN, IN, N, NAMES, Shared};
use pa::{Model, Res, Set};
use ui::{Drag, Hit};

const HELP: &str = "\
usage: aosmix [--restore | --preview FILE.ppm | --version]

Agent OS mixer. Run without arguments to open it; Esc closes it.
  --restore        make sure no aosmix node is the default device (run at login)
  --preview FILE   render the mixer to a PPM image (no Wayland needed)
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--restore") => pa::restore(),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "aosmix.ppm".into())),
        Some("-V" | "--version") => {
            println!("aosmix {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("aosmix: {e}");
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
    pool: SlotPool,
    layer: LayerSurface,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,

    pa: pa::Conn,
    mix: &'static Shared,
    model: Model,
    rec: [bool; BUS],
    presets: [bool; 4],
    theme: theme::Theme,
    font: FontVec,

    scale: i32,
    configured: bool,
    /// Full repaint needed / only the meters changed / waiting for a frame.
    dirty: bool,
    meters_dirty: bool,
    frame_pending: bool,
    save: bool,
    exit: bool,
    /// The panel without meters, and what is on screen.
    base: Vec<u8>,
    img: Vec<u8>,
    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    drag: Option<Drag>,
    pos: (f32, f32),
    /// Displayed meter levels, which fall back smoothly between readings.
    level: [[f32; 2]; N],
    tick: Instant,
    drawn: Instant,
}

fn run() -> Res<()> {
    let mut pa = pa::Conn::open("aosmix")?;
    {
        use pulseaudio::protocol::{Command, SubscriptionMask as M};
        let mask = M::SINK | M::SOURCE | M::SINK_INPUT | M::SOURCE_OUTPUT | M::SERVER;
        pa.ack(Command::Subscribe(mask))?;
    }
    let model = Model::load(&mut pa)?;
    let mix = Shared::open()?;

    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let surface = compositor.create_surface(&qh);
    let layer = LayerShell::bind(&globals, &qh)?.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay,
        Some("aosmix"),
        None,
    );
    layer.set_size(ui::W as u32, ui::H as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();

    let mut mx = Mixer {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new((ui::W * ui::H * 4.0) as usize, &shm)?,
        compositor,
        shm,
        layer,
        pointer: None,
        keyboard: None,
        pa,
        mix,
        rec: recording(),
        presets: std::array::from_fn(|i| mix::state(&(i + 1).to_string()).exists()),
        model,
        theme: theme::Theme::load(),
        font: load_font().ok_or("no font found (fc-match sans-serif)")?,
        scale: 1,
        configured: false,
        dirty: true,
        meters_dirty: false,
        frame_pending: false,
        save: false,
        exit: false,
        base: Vec::new(),
        img: Vec::new(),
        hits: Vec::new(),
        hover: None,
        drag: None,
        pos: (0.0, 0.0),
        level: [[0.0; 2]; N],
        tick: Instant::now(),
        drawn: Instant::now(),
    };

    while !mx.exit {
        queue.dispatch_pending(&mut mx)?;
        if mx.pa.changed {
            mx.model = Model::load(&mut mx.pa)?;
            mx.dirty = true;
        }
        if mx.save && mx.drag.is_none() {
            mx.save = false;
            mx.write("live");
        }
        // Meters: read the engine's peaks once a frame, fall smoothly between.
        let wait = METER_FRAME.saturating_sub(mx.drawn.elapsed());
        if wait.is_zero() {
            mx.meter();
        }
        if !mx.frame_pending && (mx.dirty || (mx.meters_dirty && wait.is_zero())) {
            mx.draw(&qh);
        }
        queue.flush()?;
        if mx.pa.buffered() {
            mx.pa.packet()?;
            continue;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: wait.max(Duration::from_millis(1)).as_nanos() as _,
        };
        let (wl, ctl) = {
            let wl_fd = guard.connection_fd();
            let mut fds = [
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(mx.pa.fd(), PollFlags::IN),
            ];
            match poll(&mut fds, Some(&ts)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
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
        if ctl {
            mx.pa.packet()?;
        }
    }
    if mx.save {
        mx.write("live");
    }
    Ok(())
}

/// Buses being recorded: their pw-record carries `node.name=aosrec.<bus>`.
fn recording() -> [bool; BUS] {
    let mut r = [false; BUS];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(c) = std::fs::read(e.path().join("cmdline")) else {
            continue;
        };
        for (b, on) in r.iter_mut().enumerate() {
            let tag = format!("node.name=aosrec.{}", NAMES[IN + b]);
            *on |= c.windows(tag.len()).any(|w| w == tag.as_bytes());
        }
    }
    r
}

impl Mixer {
    /// Take the engine's peaks; shown levels fall about 20 dB per 300 ms.
    fn meter(&mut self) {
        let k = 0.1f32.powf(self.tick.elapsed().as_secs_f32() / 0.3);
        self.tick = Instant::now();
        for (c, l) in self.level.iter_mut().enumerate() {
            for (side, l) in l.iter_mut().enumerate() {
                let v = (*l * k).max(self.mix.take(c, side));
                let v = if v < 0.001 { 0.0 } else { v };
                self.meters_dirty |= v != *l;
                *l = v;
            }
        }
    }

    fn write(&self, name: &str) {
        let path = mix::state(name);
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        if let Err(e) = std::fs::write(&path, self.mix.bytes()) {
            eprintln!("aosmix: {}: {e}", path.display());
        }
    }

    fn view(&self) -> ui::View<'_> {
        ui::View {
            m: &self.model,
            s: self.mix,
            t: &self.theme,
            font: &self.font,
            scale: self.scale as f32,
            hover: self.hover,
            drag: self.drag,
            rec: self.rec,
            presets: self.presets,
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let s = self.scale.max(1);
        let (w, h) = ((ui::W as i32) * s, (ui::H as i32) * s);
        let len = (w * h * 4) as usize;
        let surface = self.layer.wl_surface().clone();
        let mut damage = Vec::new();
        if self.dirty || self.base.len() != len {
            let mut base = std::mem::take(&mut self.base);
            base.resize(len, 0);
            self.hits = ui::paint(
                &mut draw::Canvas {
                    buf: &mut base,
                    w: w as usize,
                    h: h as usize,
                },
                &self.view(),
            );
            self.base = base;
            self.img.clone_from(&self.base);
            damage.push((0, 0, w, h));
        } else {
            // Restore the meter areas from the clean panel, then draw over them.
            for i in 0..N {
                let r = ui::meter_rect(i);
                let (x0, y0) = ((r.0 * s as f32) as usize, (r.1 * s as f32) as usize);
                let (x1, y1) = (
                    ((r.0 + r.2) * s as f32).ceil() as usize + 1,
                    ((r.1 + r.3) * s as f32).ceil() as usize + 1,
                );
                for y in y0..y1 {
                    let row = (y * w as usize + x0) * 4..(y * w as usize + x1) * 4;
                    self.img[row.clone()].copy_from_slice(&self.base[row]);
                }
                damage.push((x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32));
            }
        }
        ui::meters(
            &mut draw::Canvas {
                buf: &mut self.img,
                w: w as usize,
                h: h as usize,
            },
            &self.theme,
            s as f32,
            &self.level,
        );
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("aosmix: could not allocate a {w}x{h} buffer");
            return;
        };
        buf[..len].copy_from_slice(&self.img);
        self.dirty = false;
        self.meters_dirty = false;
        surface.set_buffer_scale(s);
        for d in damage {
            surface.damage_buffer(d.0, d.1, d.2, d.3);
        }
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        self.frame_pending = true;
        self.drawn = Instant::now();
        if buffer.attach_to(&surface).is_ok() {
            self.layer.commit();
        }
    }

    fn set(&mut self, set: Set) {
        if let Err(e) = pa::apply(&mut self.pa, &self.model, set) {
            eprintln!("aosmix: {e}");
        }
    }

    fn param(&mut self, c: usize, k: usize, v: f32) {
        let (lo, hi) = ui::range(k);
        self.mix.set(c, k, v.clamp(lo, hi));
        self.dirty = true;
        self.save = true;
    }

    fn flag(&mut self, c: usize, f: u32) {
        self.mix.toggle(c, f);
        self.dirty = true;
        self.save = true;
    }

    fn record(&mut self, b: usize) {
        let tag = format!("node.name=aosrec.{}", NAMES[IN + b]);
        let r = if self.rec[b] {
            Command::new("pkill")
                .args(["-INT", "-f", &tag])
                .status()
                .map(drop)
        } else {
            let ch = format!("AUX{},AUX{}", 2 * b, 2 * b + 1);
            Command::new("sh")
                .args(["-c", r#"d=~/Music/aosmix; mkdir -p $d && exec pw-record --target aos.out -P "{ $0 stream.dont-remix=true }" --channels 2 --channel-map $1 $d/$2-$(date +%Y%m%d-%H%M%S).flac"#])
                .args([&tag, &ch, NAMES[IN + b]])
                .spawn()
                .map(drop)
        };
        match r {
            Ok(()) => self.rec[b] ^= true,
            Err(e) => eprintln!("aosmix: recorder: {e}"),
        }
        self.dirty = true;
    }

    fn preset(&mut self, i: usize, save: bool) {
        let name = (i + 1).to_string();
        if save {
            self.write(&name);
            self.presets[i] = true;
        } else if let Ok(b) = std::fs::read(mix::state(&name)) {
            self.mix.load(&b);
            self.save = true;
        }
        self.dirty = true;
    }

    fn press(&mut self, button: u32) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        let (x, y) = self.pos;
        match (button, h) {
            (BTN_RIGHT, Hit::Fader(c) | Hit::Card(c)) => self.param(c, GAIN, 0.0),
            (BTN_RIGHT, Hit::Knob(c, k)) => self.param(c, k, 0.0),
            (BTN_RIGHT, Hit::Preset(i)) => self.preset(i, true),
            (BTN_LEFT, Hit::Preset(i)) => self.preset(i, false),
            (BTN_LEFT, Hit::Close) => self.exit = true,
            (BTN_LEFT, Hit::Fader(c)) => {
                self.drag = Some(Drag::Fader(c));
                self.param(c, GAIN, ui::fader_value(y));
            }
            (BTN_LEFT, Hit::Knob(c, k)) => {
                self.drag = Some(Drag::Knob(c, k));
                self.param(c, k, ui::knob_value(c, k, x));
            }
            (BTN_LEFT, Hit::Device(c)) => {
                if let Some(d) = pa::dev_slot(c) {
                    self.set(Set::Device(d));
                }
            }
            (BTN_LEFT, Hit::Route(c, b)) => self.flag(c, mix::route(b)),
            (BTN_LEFT, Hit::Flag(c, f)) => self.flag(c, f),
            (BTN_LEFT, Hit::Rec(b)) => self.record(b),
            (BTN_LEFT, Hit::App(n)) => self.drag = Some(Drag::App(n, x, y)),
            _ => {}
        }
    }

    fn release(&mut self) {
        if let Some(Drag::App(n, x, y)) = self.drag.take() {
            let to = match ui::hit(&self.hits, x, y) {
                Some(
                    Hit::Card(c)
                    | Hit::Fader(c)
                    | Hit::Knob(c, _)
                    | Hit::Flag(c, _)
                    | Hit::Route(c, _),
                ) if (3..IN).contains(&c) => Some(Some(c)),
                Some(Hit::Tray | Hit::App(_)) => Some(None),
                _ => None,
            };
            if let (Some(to), Some(a)) = (to, self.model.apps.get(n))
                && a.strip != to
            {
                let idx = a.idx;
                self.set(Set::App(idx, to));
            }
        }
        self.dirty = true;
    }

    fn motion(&mut self, conn: &Connection) {
        let (x, y) = self.pos;
        match self.drag {
            Some(Drag::Fader(c)) => self.param(c, GAIN, ui::fader_value(y)),
            Some(Drag::Knob(c, k)) => self.param(c, k, ui::knob_value(c, k, x)),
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

fn load_font() -> Option<FontVec> {
    let fc = Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:medium"])
        .output()
        .ok();
    let fc = fc
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    [
        fc.as_str(),
        "/usr/share/fonts/noto/NotoSans-Medium.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| FontVec::try_from_vec(std::fs::read(p).ok()?).ok())
}

/// Render the mixer with sample data to a PPM file, for checking the look.
fn preview(out: &str) -> Res<()> {
    let mut m = Model {
        virt: [Some(1), Some(2), Some(3)],
        ..Default::default()
    };
    m.sub = [
        "HyperX QuadCast S",
        "No device",
        "No device",
        "2 apps",
        "1 app",
        "1 app",
        "HyperX QuadCast S",
        "HDMI / DisplayPort",
        "No device",
        "Agent OS Mic",
        "Agent OS B2",
        "Agent OS B3",
    ]
    .map(Into::into);
    for (n, (name, strip)) in [
        ("Fortnite", Some(3)),
        ("Brave", Some(3)),
        ("Discord", Some(4)),
        ("Spotify", Some(5)),
        ("Claude", None),
    ]
    .iter()
    .enumerate()
    {
        m.apps.push(pa::App {
            idx: n as u32,
            name: (*name).into(),
            strip: *strip,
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
    let (t, font, s) = (theme::Theme::load(), load_font().ok_or("no font")?, 2.0);
    let (w, h) = ((ui::W * s) as usize, (ui::H * s) as usize);
    let mut buf = vec![0u8; w * h * 4];
    let mut c = draw::Canvas {
        buf: &mut buf,
        w,
        h,
    };
    let v = ui::View {
        m: &m,
        s: sh,
        t: &t,
        font: &font,
        scale: s,
        hover: Some(Hit::Knob(0, mix::COMP)),
        drag: None,
        rec: [false, false, false, true, false, false],
        presets: [true, true, false, false],
    };
    ui::paint(&mut c, &v);
    let lv = [0.5, 0.0, 0.0, 0.9, 0.3, 0.0, 0.7, 0.2, 0.0, 0.45, 0.0, 0.0];
    ui::meters(&mut c, &t, s, &lv.map(|v| [v, v * 0.85]));
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        // Composite over a dim wallpaper grey.
        for k in [2, 1, 0] {
            ppm.push((px[k] as u16 + 0x28 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
    }
    Ok(std::fs::write(out, ppm)?)
}

impl CompositorHandler for Mixer {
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

impl LayerShellHandler for Mixer {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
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
            self.keyboard = Some(seat.get_keyboard(qh, Esc));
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

/// Raw keyboard without xkbcommon: the only key the mixer needs is Esc.
struct Esc;

impl Dispatch2<wl_keyboard::WlKeyboard, Mixer> for Esc {
    fn event(
        &self,
        mx: &mut Mixer,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<Mixer>,
    ) {
        // evdev KEY_ESC = 1; the keymap fd is closed when the event drops.
        if let wl_keyboard::Event::Key {
            key: 1,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = ev
        {
            mx.exit = true;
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
            if ev.surface.id() != self.layer.wl_surface().id() {
                continue;
            }
            self.pos = (ev.position.0 as f32, ev.position.1 as f32);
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
                            Some((c, k, (ui::range(k).1 - ui::range(k).0) / 48.0))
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
