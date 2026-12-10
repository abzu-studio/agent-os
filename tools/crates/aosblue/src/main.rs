//! `aosblue`: the Agent OS Bluetooth panel.
//!
//! A module: a tiled window on the modules workspace (Super+` or the bar's
//! Bluetooth icon), the panel centred in its tile, closed with Esc or its
//! close button. Single-threaded: it blocks in
//! poll(2) on the Wayland socket and the system bus. While open it is
//! BlueZ's pairing agent, so phones and tablets can pair with this PC (it
//! shows the code to compare); paired devices are trusted, so they connect
//! later, audio included, with the panel closed.

mod draw;
mod theme;
mod ui;

use std::process::{Command, ExitCode};

use ab_glyph::FontVec;
use aosblue::bluez::{self, BLUEZ, Bt};
use aosblue::dbus::{Arg, Bus, CALL, ERROR, Msg, RETURN};
use rustix::event::{PollFd, PollFlags, poll};
use smithay_client_toolkit::reexports::client::{
    Connection, Proxy, QueueHandle, WEnum,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_subsurface, wl_surface},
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
            XdgShell, XdgSurface,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
    subcompositor::SubcompositorState,
};

use ui::{Act, Hit};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const AGENT: &str = "/aos/agent";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

const HELP: &str = "\
usage: aosblue [--preview FILE.ppm | --version]

Agent OS Bluetooth: pair, connect, trust and forget devices. Esc closes it.
  --preview FILE   render the panel to a PPM image (no Wayland needed)
";

/// The most a big tile enlarges the panel: larger, readable text, drawn
/// sharp at the tile's own pixels.
const MAX_FIT: f32 = 1.5;

/// A layout length in surface units at `fit`.
fn logical(len: f32, fit: f32) -> i32 {
    (len * fit).round() as i32
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "aosblue.ppm".into())),
        Some("-V" | "--version") => {
            println!("aosblue {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("aosblue: {e}");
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
    pool: SlotPool,
    /// The tile: an empty window whose subsurface `panel` is centred in it.
    window: Window,
    sub: wl_subsurface::WlSubsurface,
    panel: wl_surface::WlSurface,
    root: Option<Buffer>,
    /// The tile's logical size.
    tile: (i32, i32),
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,

    bus: Bus,
    bt: Bt,
    /// Calls in flight: serial, device path, action.
    calls: Vec<(u32, String, Act)>,
    /// A pairing request from BlueZ, answered from the panel.
    prompt: Option<Msg>,
    status: String,
    /// Devices we already asked BlueZ to trust.
    trusting: Vec<String>,
    /// We made the PC visible, so hide it again on exit.
    shown: bool,

    theme: theme::Theme,
    font: FontVec,
    scale: i32,
    /// Logical height of the surface, which follows the content.
    h: f32,
    configured: bool,
    dirty: bool,
    exit: bool,
    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    pos: (f32, f32),
    /// The power switch's glass knob: where it is (0 off, 1 on) and how pressed.
    knob: (aosglass::Spring, aosglass::Spring),
    /// The pointer is held on the switch.
    held: bool,
    /// When the knob last moved (its springs step by real time).
    tick: std::time::Instant,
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
    window.set_app_id("aosblue");
    window.set_title("Bluetooth");
    let (sub, panel) = SubcompositorState::bind(compositor.wl_compositor().clone(), &globals, &qh)?
        .create_subsurface(window.wl_surface().clone(), &qh);
    sub.set_desync();
    window.commit();

    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new((ui::W * 600.0 * 4.0) as usize, &shm)?,
        compositor,
        shm,
        window,
        sub,
        panel,
        root: None,
        tile: (0, 0),
        pointer: None,
        keyboard: None,
        bus,
        bt,
        calls: Vec::new(),
        prompt: None,
        status: String::new(),
        trusting: Vec::new(),
        shown: false,
        theme: theme::Theme::load(),
        font: load_font().ok_or("no font found (fc-match sans-serif)")?,
        scale: 1,
        h: 200.0,
        configured: false,
        dirty: true,
        exit: false,
        hits: Vec::new(),
        hover: None,
        pos: (0.0, 0.0),
        knob: Default::default(),
        held: false,
        tick: std::time::Instant::now(),
    };
    let on = app.bt.adapter.as_ref().is_some_and(|a| a.powered) as u8 as f32;
    app.knob.0 = aosglass::Spring { x: on, v: 0.0 };
    app.register();

    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        let moving = app.step_knob();
        if app.dirty {
            app.draw(&qh);
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (wl, bus) = {
            let wl_fd = guard.connection_fd();
            let mut fds = [
                PollFd::new(&wl_fd, PollFlags::IN),
                PollFd::new(&app.bus, PollFlags::IN),
            ];
            // While the knob moves, wake for its next frame; otherwise sleep.
            let frame = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 6_000_000,
            };
            match poll(&mut fds, moving.then_some(&frame)) {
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
                // Trust what pairs while the panel is open, so it can
                // reconnect (and stream audio) when the panel is closed.
                let new: Vec<String> = self
                    .bt
                    .devs
                    .iter()
                    .filter(|d| d.paired && !d.trusted && !self.trusting.contains(&d.path))
                    .map(|d| d.path.clone())
                    .collect();
                for p in new {
                    let _ = bluez::set(&mut self.bus, &p, DEVICE, "Trusted", true);
                    self.trusting.push(p);
                }
            }
        }
    }

    /// org.bluez.Agent1. Confirmations wait for the user; the rest answer now.
    fn agent(&mut self, m: Msg) {
        let dev = m.arg(0).str().unwrap_or("").to_owned();
        let r = match m.member.as_str() {
            "RequestConfirmation" | "RequestAuthorization" => {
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
            "RequestPinCode" => self.bus.reply(&m, &[Arg::Str("0000")]),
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

    /// Step the switch's springs (the kit's Switch: the knob swells into a clear
    /// lens while held or crossing, then settles). True while it still moves.
    fn step_knob(&mut self) -> bool {
        let now = std::time::Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        let target = self.bt.adapter.as_ref().is_some_and(|a| a.powered) as u8 as f32;
        let crossing = (self.knob.0.x - target).abs() > 0.08;
        let a = self.knob.0.step(target, 15.0, 0.7, dt);
        let (o, z) = aosglass::PRESS;
        let b = self
            .knob
            .1
            .step((self.held || crossing) as u8 as f32, o, z, dt);
        self.dirty |= a || b;
        a || b
    }

    fn press(&mut self) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        self.held = h == Hit::Power;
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
                let path = self.bt.devs[i].path.clone();
                self.call(&path, act);
                return;
            }
            Hit::Answer(yes) => {
                let Some(m) = self.prompt.take() else { return };
                if yes {
                    self.bus.reply(&m, &[])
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
        let s = self.scale.max(1);
        let mut v = ui::View {
            bt: &self.bt,
            t: &self.theme,
            font: &self.font,
            scale: s as f32,
            h: self.h,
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
            knob: (self.knob.0.x, self.knob.1.x),
        };
        // Measure first: the panel follows the content's height, re-centred.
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
        if need != self.h {
            self.h = need;
            self.place();
        }
        v.h = self.h;
        let fit = self.fit();
        let (w, h) = (logical(ui::W, fit) * s, logical(self.h, fit) * s);
        v.scale = w as f32 / ui::W;
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("aosblue: could not allocate a {w}x{h} buffer");
            return;
        };
        self.hits = ui::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        )
        .0;
        self.dirty = false;
        let surface = &self.panel;
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        let _ = qh;
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
    }

    /// The panel's size in its tile: as large as fits, up to `MAX_FIT`.
    fn fit(&self) -> f32 {
        (self.tile.0 as f32 / ui::W)
            .min(self.tile.1 as f32 / self.h)
            .min(MAX_FIT)
    }

    /// Centre the panel in the tile (the move lands with the window's commit).
    fn place(&self) {
        let ((tw, th), fit) = (self.tile, self.fit());
        self.sub.set_position(
            (tw - logical(ui::W, fit)) / 2,
            (th - logical(self.h, fit)) / 2,
        );
        self.window.commit();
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

/// Render the panel with sample devices to a PPM file, for checking the look.
fn preview(out: &str) -> Res<()> {
    use aosblue::bluez::{Adapter, Dev};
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
            name: "archlinux".into(),
            powered: true,
            discovering: true,
            discoverable: true,
        }),
        devs: vec![
            dev("J's iPad", "computer", true, true, None, None),
            dev(
                "WH-1000XM5",
                "audio-headphones",
                true,
                false,
                None,
                Some(80),
            ),
            dev(
                "Xbox Wireless Controller",
                "input-gaming",
                true,
                true,
                None,
                Some(55),
            ),
            dev("iPhone", "phone", false, false, Some(-52), None),
            dev("LE-Bose Flex", "audio-card", false, false, Some(-84), None),
        ],
    };
    let (t, font, s) = (theme::Theme::load(), load_font().ok_or("no font")?, 2.0);
    let busy = [("/org/bluez/hci0/dev_WH-1000XM5".to_owned(), Act::Connect)];
    let mut v = ui::View {
        bt: &bt,
        t: &t,
        font: &font,
        scale: s,
        h: 0.0,
        hover: Some(Hit::Dev(0, Act::Disconnect)),
        busy: &busy,
        prompt: Some(("iPhone", Some(482_913))),
        status: "",
        // AOSBLUE_KNOB="0.5,1": the switch mid-way and held, to see the lens.
        knob: std::env::var("AOSBLUE_KNOB")
            .ok()
            .and_then(|k| {
                k.split_once(',')
                    .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
            })
            .unwrap_or((1.0, 0.0)),
    };
    v.h = ui::paint(
        &mut draw::Canvas {
            buf: &mut [],
            w: 0,
            h: 0,
        },
        &v,
    )
    .1
    .ceil();
    let (w, h) = ((ui::W * s) as usize, (v.h * s) as usize);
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

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        w: &Window,
        c: WindowConfigure,
        _: u32,
    ) {
        // Tiled, the compositor sizes the tile and the panel scales to it,
        // never squeezed; floating, the tile is the panel.
        let tile = |v: Option<std::num::NonZeroU32>, d: f32| v.map_or(d as i32, |v| v.get() as i32);
        self.tile = (tile(c.new_size.0, ui::W), tile(c.new_size.1, self.h));
        w.set_window_geometry(0, 0, self.tile.0 as u32, self.tile.1 as u32);
        if self.root.is_none()
            && let Ok((b, px)) = self.pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888)
        {
            px.fill(0);
            let _ = b.attach_to(w.wl_surface());
            self.root = Some(b);
        }
        self.place();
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

/// Raw keyboard without xkbcommon: the only key the panel needs is Esc.
struct Esc;

impl Dispatch2<wl_keyboard::WlKeyboard, App> for Esc {
    fn event(
        &self,
        app: &mut App,
        _: &wl_keyboard::WlKeyboard,
        ev: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        // evdev KEY_ESC = 1; the keymap fd is closed when the event drops.
        if let wl_keyboard::Event::Key {
            key: 1,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = ev
        {
            app.exit = true;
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
            if ev.surface.id() != self.panel.id() {
                continue;
            }
            let fit = self.fit();
            self.pos = (ev.position.0 as f32 / fit, ev.position.1 as f32 / fit);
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
                } => self.held = false,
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
