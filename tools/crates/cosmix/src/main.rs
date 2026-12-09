//! `cosmix`: the Claude OS mixer.
//!
//! A centred layer-shell panel over the desktop, opened on demand and closed
//! with Esc or its close button. Single-threaded: it blocks in poll(2) on the
//! Wayland socket and two PulseAudio connections (changes, peak meters).
//! Meters repaint only their own rectangles, at most once per frame.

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

use pa::{Model, Res, Set};
use ui::{Drag, Hit};

const HELP: &str = "\
usage: cosmix [--restore | --preview FILE.ppm | --version]

Claude OS mixer. Run without arguments to open it; Esc closes it.
  --restore        apply the saved faders, mutes and routes (run at login)
  --preview FILE   render the mixer to a PPM image (no Wayland needed)
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--restore") => pa::restore(),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "cosmix.ppm".into())),
        Some("-V" | "--version") => {
            println!("cosmix {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("cosmix: {e}");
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
    meters: Option<pa::Meters>,
    model: Model,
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
    level: [f32; 6],
    tick: Instant,
    drawn: Instant,
}

fn run() -> Res<()> {
    let mut pa = pa::Conn::open("cosmix")?;
    {
        use pulseaudio::protocol::{Command, SubscriptionMask as M};
        let mask = M::SINK | M::SOURCE | M::SINK_INPUT | M::SOURCE_OUTPUT | M::SERVER;
        pa.ack(Command::Subscribe(mask))?;
    }
    let model = Model::load(&mut pa)?;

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
        Some("cosmix"),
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
        meters: pa::Meters::open(&model)
            .map_err(|e| eprintln!("cosmix: meters off: {e}"))
            .ok(),
        pa,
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
        level: [0.0; 6],
        tick: Instant::now(),
        drawn: Instant::now(),
    };

    while !mx.exit {
        queue.dispatch_pending(&mut mx)?;
        if mx.pa.changed {
            mx.model = Model::load(&mut mx.pa)?;
            mx.dirty = true;
            if std::mem::take(&mut mx.save) {
                pa::save(&mx.model);
            }
        }
        // Meters repaint at most 30 times a second, and fall smoothly while lit.
        let lit = mx.level.iter().any(|&l| l > 0.0);
        let wait = METER_FRAME.saturating_sub(mx.drawn.elapsed());
        if !mx.frame_pending && (mx.dirty || ((mx.meters_dirty || lit) && wait.is_zero())) {
            mx.decay();
            mx.draw(&qh);
        }
        queue.flush()?;
        let (ctl, met) = (
            mx.pa.buffered(),
            mx.meters.as_ref().is_some_and(|m| m.c.buffered()),
        );
        if ctl || met {
            mx.read_audio(ctl, met)?;
            continue;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: wait.max(Duration::from_millis(1)).as_nanos() as _,
        };
        let (wl, ctl, met) = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(mx.pa.fd(), PollFlags::IN),
            ];
            if let Some(m) = &mx.meters {
                fds.push(PollFd::new(m.c.fd(), PollFlags::IN));
            }
            match poll(&mut fds, (lit || mx.meters_dirty).then_some(&ts)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let ready = |f: &PollFd| !f.revents().is_empty();
            (
                ready(&fds[0]),
                ready(&fds[1]),
                fds.get(2).is_some_and(ready),
            )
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
        mx.read_audio(ctl, met)?;
    }
    if mx.save {
        pa::save(&Model::load(&mut mx.pa)?);
    }
    Ok(())
}

impl Mixer {
    fn read_audio(&mut self, ctl: bool, met: bool) -> Res<()> {
        if ctl {
            self.pa.packet()?;
        }
        if met
            && let Some(m) = &mut self.meters
            && let Some((i, v)) = m.read()?
        {
            self.decay();
            if v > self.level[i] {
                self.level[i] = v;
                self.meters_dirty = true;
            }
        }
        Ok(())
    }

    /// Peak-hold style fall: about 20 dB per 300 ms.
    fn decay(&mut self) {
        let dt = self.tick.elapsed().as_secs_f32();
        self.tick = Instant::now();
        let k = 0.1f32.powf(dt / 0.3);
        for l in &mut self.level {
            *l = if *l * k < 0.001 { 0.0 } else { *l * k };
        }
    }

    fn view(&self) -> ui::View<'_> {
        ui::View {
            m: &self.model,
            t: &self.theme,
            font: &self.font,
            scale: self.scale as f32,
            hover: self.hover,
            drag: self.drag,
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
            for i in 0..pa::STRIPS.len() {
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
            eprintln!("cosmix: could not allocate a {w}x{h} buffer");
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
        self.save = true;
        if let Err(e) = pa::apply(&mut self.pa, &self.model, set) {
            eprintln!("cosmix: {e}");
        }
    }

    fn set_vol(&mut self, i: usize, v: f32) {
        self.model.strips[i].vol = v.clamp(0.0, 1.0);
        self.dirty = true;
        self.set(Set::Vol(i, self.model.strips[i].vol));
    }

    fn press(&mut self, button: u32) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        match (button, h) {
            (BTN_RIGHT, Hit::Fader(i) | Hit::Card(i)) => self.set_vol(i, 1.0),
            (BTN_LEFT, Hit::Close) => self.exit = true,
            (BTN_LEFT, Hit::Fader(i)) => {
                self.drag = Some(Drag::Fader(i));
                self.set_vol(i, ui::fader_value(self.pos.1));
            }
            (BTN_LEFT, Hit::Device(i)) => self.set(Set::Device(i)),
            (BTN_LEFT, Hit::Route(i, b)) => self.set(Set::Route(i, b)),
            (BTN_LEFT, Hit::Mute(i)) => self.set(Set::Mute(i)),
            (BTN_LEFT, Hit::App(n)) => self.drag = Some(Drag::App(n, self.pos.0, self.pos.1)),
            _ => {}
        }
    }

    fn release(&mut self) {
        if let Some(Drag::App(n, x, y)) = self.drag.take() {
            let to = match ui::hit(&self.hits, x, y) {
                Some(Hit::Card(i) | Hit::Fader(i) | Hit::Mute(i) | Hit::Route(i, _))
                    if (1..pa::INPUTS).contains(&i) =>
                {
                    Some(Some(i))
                }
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
            Some(Drag::Fader(i)) => self.set_vol(i, ui::fader_value(y)),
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
    let mut m = Model::default();
    let subs = [
        "HyperX QuadCast S",
        "2 apps",
        "1 app",
        "1 app",
        "HyperX QuadCast S",
        "Claude OS Mic",
    ];
    for (i, st) in m.strips.iter_mut().enumerate() {
        st.vol = [0.92, 0.8, 0.66, 0.5, 0.85, 1.0][i];
        st.mute = i == 3;
        st.sub = subs[i].into();
        if i < pa::INPUTS {
            st.route = [(i != 0).then_some((0, true)), Some((0, i == 0))];
        }
    }
    for (n, (name, strip)) in [
        ("Fortnite", Some(1)),
        ("Brave", Some(1)),
        ("Discord", Some(2)),
        ("Spotify", Some(3)),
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
        t: &t,
        font: &font,
        scale: s,
        hover: Some(Hit::Route(1, 1)),
        drag: None,
    };
    ui::paint(&mut c, &v);
    ui::meters(&mut c, &t, s, &[0.5, 0.9, 0.3, 0.0, 0.7, 0.45]);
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
                    if let Some(Hit::Fader(i) | Hit::Card(i)) =
                        ui::hit(&self.hits, self.pos.0, self.pos.1)
                        && steps != 0.0
                    {
                        self.set_vol(i, self.model.strips[i].vol - steps * 0.02);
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
