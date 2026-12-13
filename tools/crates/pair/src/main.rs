//! `pair`: the Agent OS Bluetooth panel.
//!
//! A module: a tiled window on the modules workspace (Super+` or the bar's
//! Bluetooth icon) that fills its tile, closed with Esc. Single-threaded: it blocks in
//! poll(2) on the Wayland socket and the system bus. While open it is
//! BlueZ's pairing agent, so phones and tablets can pair with this PC (it
//! shows the code to compare); paired devices are trusted, so they connect
//! later, audio included, with the panel closed.

use ink::draw;
use ink::theme;
mod ui;

use std::process::ExitCode;

use ab_glyph::FontVec;
use pair::bluez::{self, BLUEZ, Bt};
use pair::dbus::{Arg, Bus, CALL, ERROR, Msg, RETURN};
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

use ui::{Act, Hit};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const AGENT: &str = "/aos/agent";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

const HELP: &str = "\
usage: pair [--preview FILE.ppm | --version]

Agent OS Bluetooth: pair, connect, trust and forget devices. Esc closes it.
  --preview FILE   render the panel to a PPM image (no Wayland needed)
";

/// The most a big window enlarges text and controls; past it rows just
/// get wider.
const MAX_ZOOM: f32 = 1.5;

fn main() -> ExitCode {
    ink::log_panics("pair");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "pair.ppm".into())),
        Some("-V" | "--version") => {
            println!("pair {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("pair: {e}");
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
    /// The size the compositor gave the window (tiled); none while it lets
    /// the panel choose (floating), when it hugs the content.
    tile: Option<(i32, i32)>,
    /// Layout units per logical pixel, so pointer positions map back.
    zoom: f32,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Shift held (Shift+Tab steps back).
    shift: bool,

    bus: Bus,
    bt: Bt,
    /// Calls in flight: serial, device path, action.
    calls: Vec<(u32, String, Act)>,
    /// A pairing request from BlueZ, answered from the panel.
    prompt: Option<Msg>,
    status: String,
    /// We made the PC visible, so hide it again on exit.
    shown: bool,

    theme: theme::Theme,
    font: FontVec,
    sc: ink::scale::Scale,
    configured: bool,
    dirty: bool,
    exit: bool,
    hits: Vec<(ui::Rect, Hit)>,
    /// The devices as last painted: a tap acts on what it showed, even if
    /// BlueZ reordered the list since.
    painted: Vec<String>,
    hover: Option<Hit>,
    /// The screen reader's view (module a11y, screen reader on).
    reader: Option<ink::reader::Reader>,
    pos: (f32, f32),
}

fn run() -> Res<()> {
    let mut bus = Bus::system()?;
    let bt = Bt::open(&mut bus).unwrap_or_default();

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
    window.set_app_id("pair");
    window.set_title("Pair");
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
        bus,
        bt,
        calls: Vec::new(),
        prompt: None,
        status: String::new(),
        shown: false,
        theme: theme::Theme::load(),
        font: ink::font("").ok_or("no font found")?,
        sc,
        configured: false,
        dirty: true,
        exit: false,
        hits: Vec::new(),
        painted: Vec::new(),
        hover: None,
        reader: ink::reader::Reader::new("Pair"),
        pos: (0.0, 0.0),
    };
    app.register();

    let watch = ink::ThemeWatch::new()?;
    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        if app.dirty {
            app.draw(&qh);
        }
        app.pool.trim();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (wl, bus, th, rd) = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(&app.bus, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            if let Some(r) = &app.reader {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
            }
            match poll(&mut fds, app.pool.wait(None).as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(0), r(1), r(2), r(3))
        };
        if rd {
            app.ask();
        }
        if th && watch.fired() {
            app.theme = theme::Theme::load();
            ink::reader::sync(&mut app.reader, "Pair");
            app.dirty = true;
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
        if bus {
            for m in app.bus.read()? {
                app.message(m);
            }
        }
    }
    if app.shown
        && let Some(a) = &app.bt.adapter
    {
        let _ = bluez::set(&mut app.bus, &a.path, ADAPTER, "Discoverable", false);
    }
    Ok(())
}

impl App {
    /// Become BlueZ's default agent (again after bluetoothd restarts).
    fn register(&mut self) {
        if self.bt.adapter.is_none() {
            return;
        }
        let m = "org.bluez.AgentManager1";
        let _ = self.bus.call(
            BLUEZ,
            "/org/bluez",
            m,
            "RegisterAgent",
            &[Arg::Path(AGENT), Arg::Str("DisplayYesNo")],
        );
        let _ = self.bus.call(
            BLUEZ,
            "/org/bluez",
            m,
            "RequestDefaultAgent",
            &[Arg::Path(AGENT)],
        );
    }

    fn name(&self, path: &str) -> String {
        self.bt
            .devs
            .iter()
            .find(|d| d.path == path)
            .map_or("the device", |d| d.label())
            .to_owned()
    }

    fn message(&mut self, m: Msg) {
        self.dirty = true;
        match m.kind {
            CALL if m.path == AGENT => self.agent(m),
            RETURN | ERROR => {
                let Some(i) = self.calls.iter().position(|c| c.0 == m.reply) else {
                    return;
                };
                let (_, path, act) = self.calls.remove(i);
                if m.kind == ERROR {
                    let why = m.arg(0).str().unwrap_or(&m.error).to_owned();
                    self.status = format!(
                        "{} {}: {why}",
                        self.name(&path),
                        act.doing().trim_end_matches('…').to_lowercase()
                    );
                } else if act == Act::Pair {
                    // Paired from here: trust it so it reconnects (and streams
                    // audio) by itself, then connect.
                    let _ = bluez::set(&mut self.bus, &path, DEVICE, "Trusted", true);
                    self.call(&path, Act::Connect);
                }
            }
            _ => {
                let had = self.bt.adapter.is_some();
                match self.bt.update(&mut self.bus, &m) {
                    Ok(true) if !had && self.bt.adapter.is_some() => self.register(),
                    Ok(_) => {}
                    Err(e) => self.status = format!("BlueZ: {e}"),
                }
            }
        }
    }

    /// org.bluez.Agent1. Confirmations wait for the user; the rest answer now.
    /// A device that asks for a PIN gets the usual "0000" only when the user
    /// is pairing it from here; otherwise the user is asked first.
    fn agent(&mut self, m: Msg) {
        let dev = m.arg(0).str().unwrap_or("").to_owned();
        let ours = self.calls.iter().any(|c| c.1 == dev && c.2 == Act::Pair);
        let r = match m.member.as_str() {
            "RequestPinCode" if ours => self.bus.reply(&m, &[Arg::Str("0000")]),
            "RequestConfirmation" | "RequestAuthorization" | "RequestPinCode" => {
                if let Some(old) = self.prompt.take() {
                    let _ = self.bus.error(&old, "org.bluez.Error.Canceled");
                }
                self.prompt = Some(m);
                return;
            }
            "Cancel" => {
                if let Some(old) = self.prompt.take() {
                    let _ = self.bus.error(&old, "org.bluez.Error.Canceled");
                }
                self.bus.reply(&m, &[])
            }
            "DisplayPasskey" => {
                let code = m.arg(1).int().unwrap_or(0);
                self.status = format!("Type {code:06} on {}, then Enter", self.name(&dev));
                self.bus.reply(&m, &[])
            }
            "DisplayPinCode" => {
                self.status = format!(
                    "Type {} on {}, then Enter",
                    m.arg(1).str().unwrap_or(""),
                    self.name(&dev)
                );
                self.bus.reply(&m, &[])
            }
            // Only paired devices get here: accept their services.
            "AuthorizeService" | "Release" => self.bus.reply(&m, &[]),
            _ => self.bus.error(&m, "org.bluez.Error.Rejected"),
        };
        if let Err(e) = r {
            self.status = format!("BlueZ: {e}");
        }
    }

    fn call(&mut self, path: &str, act: Act) {
        self.status.clear();
        let r = match act {
            Act::Connect => self.bus.call(BLUEZ, path, DEVICE, "Connect", &[]),
            Act::Disconnect => self.bus.call(BLUEZ, path, DEVICE, "Disconnect", &[]),
            Act::Pair => self.bus.call(BLUEZ, path, DEVICE, "Pair", &[]),
            Act::Trust => {
                let on = !self.bt.devs.iter().any(|d| d.path == path && d.trusted);
                bluez::set(&mut self.bus, path, DEVICE, "Trusted", on)
            }
            Act::Forget => {
                let a = self
                    .bt
                    .adapter
                    .as_ref()
                    .map_or("", |a| a.path.as_str())
                    .to_owned();
                self.bus
                    .call(BLUEZ, &a, ADAPTER, "RemoveDevice", &[Arg::Path(path)])
            }
        };
        match r {
            Ok(s) => self.calls.push((s, path.into(), act)),
            Err(e) => self.status = format!("BlueZ: {e}"),
        }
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
                if let Some(r) = self.hits.iter().find(|x| Some(x.1) == self.hover) {
                    self.pos = centre(r.0);
                    self.press();
                }
            }
            Key::Left | Key::Right => {}
        }
    }

    fn press(&mut self) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        self.dirty = true;
        let Some(a) = self.bt.adapter.clone() else {
            self.exit |= h == Hit::Close;
            return;
        };
        let r = match h {
            Hit::Close => {
                self.exit = true;
                return;
            }
            Hit::Power => bluez::set(&mut self.bus, &a.path, ADAPTER, "Powered", !a.powered),
            Hit::Scan if a.discovering => {
                self.shown = false;
                let _ = bluez::set(&mut self.bus, &a.path, ADAPTER, "Discoverable", false);
                self.bus.call(BLUEZ, &a.path, ADAPTER, "StopDiscovery", &[])
            }
            Hit::Scan => {
                // Visible and pairable too, so a phone can find this PC.
                self.shown = true;
                let _ = bluez::set(&mut self.bus, &a.path, ADAPTER, "Pairable", true);
                let _ = bluez::set(&mut self.bus, &a.path, ADAPTER, "Discoverable", true);
                self.bus
                    .call(BLUEZ, &a.path, ADAPTER, "StartDiscovery", &[])
            }
            Hit::Dev(i, act) => {
                if let Some(path) = self.painted.get(i).cloned() {
                    self.call(&path, act);
                }
                return;
            }
            Hit::Answer(yes) => {
                let Some(m) = self.prompt.take() else { return };
                if yes {
                    // The user said yes: trust it, as if paired from here.
                    if let Some(d) = m.arg(0).str() {
                        let _ = bluez::set(&mut self.bus, d, DEVICE, "Trusted", true);
                    }
                    if m.member == "RequestPinCode" {
                        self.bus.reply(&m, &[Arg::Str("0000")])
                    } else {
                        self.bus.reply(&m, &[])
                    }
                } else {
                    self.bus.error(&m, "org.bluez.Error.Rejected")
                }
            }
        };
        if let Err(e) = r {
            self.status = format!("BlueZ: {e}");
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let prompt_name = self
            .prompt
            .as_ref()
            .map(|m| self.name(m.arg(0).str().unwrap_or("")));
        let busy: Vec<(String, Act)> = self.calls.iter().map(|c| (c.1.clone(), c.2)).collect();
        let s = self.sc.get();
        let mut v = ui::View {
            bt: &self.bt,
            t: &self.theme,
            font: &self.font,
            scale: s,
            w: ui::W,
            hover: self.hover,
            busy: &busy,
            prompt: prompt_name.as_deref().map(|n| {
                let m = self.prompt.as_ref().unwrap();
                (
                    n,
                    (m.member == "RequestConfirmation").then(|| m.arg(1).int().unwrap_or(0) as u32),
                )
            }),
            status: &self.status,
        };
        // Measure first: text and controls grow with the window up to
        // MAX_ZOOM, as long as the content still fits its height, and rows
        // span the width that leaves. Floating, the window hugs the content.
        let need = ui::paint(
            &mut draw::Canvas {
                buf: &mut [],
                w: 0,
                h: 0,
            },
            &v,
        )
        .1
        .ceil();
        let (tw, th) = self.tile.unwrap_or((ui::W as i32, need as i32));
        self.zoom = (tw as f32 / ui::W)
            .min(th as f32 / need)
            .min(MAX_ZOOM * ink::a11y::text());
        v.w = tw as f32 / self.zoom;
        v.scale = s * self.zoom;
        let (w, h) = self.sc.px(tw, th);
        let Ok((buffer, buf)) = self.pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            eprintln!("pair: could not allocate a {w}x{h} buffer");
            return;
        };
        self.painted = self.bt.devs.iter().map(|d| d.path.clone()).collect();
        if self.reader.is_some() {
            ink::reader::record();
        }
        self.hits = ui::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        )
        .0;
        if let Some(r) = &mut self.reader {
            r.show(&self.hits, v.scale, self.hover);
        }
        self.dirty = false;
        let surface = self.window.wl_surface();
        self.sc.set(surface, tw, th);
        surface.damage_buffer(0, 0, w, h);
        let _ = qh;
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
        self.pool.shown(buffer);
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
        let h = ui::hit(&self.hits, self.pos.0, self.pos.1);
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
}

/// Render the panel with sample devices to a PPM file, for checking the look.
fn preview(out: &str) -> Res<()> {
    use pair::bluez::{Adapter, Dev};
    let dev = |n: &str, icon: &str, paired, connected, rssi, battery| Dev {
        path: format!("/org/bluez/hci0/dev_{n}"),
        addr: "00:11:22:33:44:55".into(),
        name: n.into(),
        icon: icon.into(),
        paired,
        trusted: paired,
        connected,
        rssi,
        battery,
    };
    let bt = Bt {
        adapter: Some(Adapter {
            path: "/org/bluez/hci0".into(),
            name: "agent-os".into(),
            powered: true,
            discovering: true,
            discoverable: true,
        }),
        devs: vec![
            dev("Tablet", "computer", true, true, None, None),
            dev(
                "Wireless Headphones",
                "audio-headphones",
                true,
                false,
                None,
                Some(80),
            ),
            dev(
                "Game Controller",
                "input-gaming",
                true,
                true,
                None,
                Some(55),
            ),
            dev("Phone", "phone", false, false, Some(-52), None),
            dev(
                "Bluetooth Speaker",
                "audio-card",
                false,
                false,
                Some(-84),
                None,
            ),
        ],
    };
    let (t, font, s) = (theme::Theme::load(), ink::font("").ok_or("no font")?, 2.0);
    let busy = [(
        "/org/bluez/hci0/dev_Wireless Headphones".to_owned(),
        Act::Connect,
    )];
    let v = ui::View {
        bt: &bt,
        t: &t,
        font: &font,
        scale: s,
        w: ui::W,
        hover: Some(Hit::Dev(0, Act::Disconnect)),
        busy: &busy,
        prompt: Some(("Phone", Some(482_913))),
        status: "",
    };
    let need = ui::paint(
        &mut draw::Canvas {
            buf: &mut [],
            w: 0,
            h: 0,
        },
        &v,
    )
    .1
    .ceil();
    let (w, h) = ((ui::W * s) as usize, (need * s) as usize);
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
        // Tiled, the panel fills the size it is given; floating, it picks its own.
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
