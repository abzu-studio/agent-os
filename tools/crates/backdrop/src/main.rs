//! `backdrop`: the Agent OS wallpaper, Depth or the live Hyprland keybinds.
//!
//! A Wayland layer-shell client on the background layer. It reads
//! `hyprctl binds` over Hyprland's request socket, draws once into a
//! shared-memory buffer, then sleeps in poll(2) until Hyprland reports
//! `configreloaded` or the choice in `~/.config/agent-os/wallpaper` changes
//! (inotify); it redraws only if what it shows actually changed.

mod binds;
use ink::draw;
mod paint;
mod theme;

use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use ab_glyph::FontVec;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::inotify;
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle,
    backend::WaylandError,
    globals::registry_queue_init,
    protocol::{wl_output, wl_shm, wl_surface},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Height of rail's strip, kept clear when centring the layout.
const BAR: f32 = 34.0;

fn main() -> ExitCode {
    ink::log_panics("backdrop");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("toggle") => toggle(),
        Some("--preview") => preview(
            &args.next().unwrap_or_else(|| "backdrop.ppm".into()),
            args.next().and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            }),
        ),
        Some(_) => {
            print!(
                "usage: backdrop [toggle | --preview FILE.ppm [WxH]]\n\nThe Agent OS wallpaper: Depth, or the live Hyprland keybinds.\ntoggle  switch between the two (Super+Shift+W)\n"
            );
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            ink::journal("backdrop", 3, &e.to_string());
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

/// Which wallpaper shows: `keys` in this file for the keybinds, else Depth.
fn choice() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/agent-os/wallpaper")
}

fn keys() -> bool {
    std::fs::read_to_string(choice()).is_ok_and(|s| s.trim() == "keys")
}

/// Switch between Depth and the keybinds; a running backdrop redraws on the write.
fn toggle() -> Res<()> {
    Ok(std::fs::write(
        choice(),
        if keys() { "depth\n" } else { "keys\n" },
    )?)
}

fn hypr_dir() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    let d = PathBuf::from(rt).join("hypr").join(&sig);
    Some(if d.exists() {
        d
    } else {
        PathBuf::from("/tmp/hypr").join(sig)
    })
}

fn read_binds(dir: &std::path::Path) -> Vec<binds::Group> {
    let text = UnixStream::connect(dir.join(".socket.sock")).and_then(|mut s| {
        s.write_all(b"binds")?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    });
    binds::condense(&binds::parse(&text.unwrap_or_default()))
}

/// fontconfig's pick first (file and face index, for collections like Inter.ttc), then `fallback`.
fn font(pattern: &str, fallback: &str) -> Option<FontVec> {
    let fc = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", pattern])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let (f, i) = fc.split_once('\n').unwrap_or_default();
    [(f, i.parse().unwrap_or(0)), (fallback, 0)]
        .iter()
        .find_map(|&(p, i)| FontVec::try_from_vec_and_index(std::fs::read(p).ok()?, i).ok())
}

fn fonts() -> Res<paint::Fonts> {
    Ok(paint::Fonts {
        sans: ink::font("").ok_or("no font found")?,
        mono: font(
            "monospace:bold",
            "/usr/share/fonts/noto/NotoSansMono-Bold.ttf",
        )
        .ok_or("no monospace font found")?,
    })
}

/// Render to a binary PPM without Wayland, for checking the look.
fn preview(out: &str, size: Option<(usize, usize)>) -> Res<()> {
    let (w, h) = size.unwrap_or((2560, 1440));
    let groups = hypr_dir().map(|d| read_binds(&d)).unwrap_or_default();
    let mut buf = vec![0u8; w * h * 4];
    paint::paint(
        &mut draw::Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &fonts()?,
        &theme::Theme::load(),
        &groups,
        BAR * h as f32 / 1440.0,
        keys(),
    );
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    ppm.extend(
        buf.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]]),
    );
    Ok(std::fs::write(out, ppm)?)
}

struct Wall {
    registry: RegistryState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: ink::shm::Pool,
    shell: LayerShell,
    layer: LayerSurface,
    /// The layer closed with no screen to move to: open it when one comes.
    lost: bool,
    fonts: paint::Fonts,
    groups: Vec<binds::Group>,
    theme: theme::Theme,
    keys: bool,
    size: (u32, u32),
    scaler: ink::scale::Scaler,
    sc: ink::scale::Scale,
    dirty: bool,
}

fn run() -> Res<()> {
    let dir = hypr_dir().ok_or("not running under Hyprland")?;
    let mut events = UnixStream::connect(dir.join(".socket2.sock"))?;
    events.set_nonblocking(true)?;
    // The choice file must exist to be watched; writers truncate it in place.
    let file = choice();
    if !file.exists() {
        std::fs::write(&file, "depth\n")?;
    }
    let ino = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
    let watch = || inotify::add_watch(&ino, &file, inotify::WatchFlags::CLOSE_WRITE);
    watch()?;

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shell = LayerShell::bind(&globals, &qh)?;
    let layer = new_layer(&compositor, &shell, &qh);
    let scaler = ink::scale::Scaler::bind(&globals, &qh);
    let sc = scaler.surface(layer.wl_surface(), &qh);

    let mut w = Wall {
        registry: RegistryState::new(&globals),
        output: OutputState::new(&globals, &qh),
        shm: Shm::bind(&globals, &qh)?,
        pool: Default::default(),
        compositor,
        shell,
        layer,
        lost: false,
        fonts: fonts()?,
        groups: read_binds(&dir),
        theme: theme::Theme::load(),
        keys: keys(),
        size: (0, 0),
        scaler,
        sc,
        dirty: false,
    };

    let mut ev = Vec::new();
    loop {
        queue.dispatch_pending(&mut w)?;
        // Not before the layer is configured (at start, or reopened on another
        // screen): a zero size would ask for an empty pool, a protocol error.
        if w.dirty && w.size.0 > 0 {
            w.draw()?;
        }
        w.pool.trim();
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (wl, hy, pick) = {
            let (fd, efd) = (guard.connection_fd(), events.as_fd());
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&efd, PollFlags::IN),
                PollFd::new(&ino, PollFlags::IN),
            ];
            // Asleep until something happens, or the pool is due to be freed.
            let wait = w.pool.wait(None);
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) => (
                    !fds[0].revents().is_empty(),
                    !fds[1].revents().is_empty(),
                    !fds[2].revents().is_empty(),
                ),
                Err(rustix::io::Errno::INTR) => (false, false, false),
                Err(e) => return Err(e.into()),
            }
        };
        if pick {
            let mut b = [0u8; 1024];
            while rustix::io::read(&ino, &mut b).is_ok_and(|n| n > 0) {}
            // A file replaced rather than rewritten drops the watch: take it again.
            let _ = watch();
            let k = keys();
            if k != w.keys {
                w.keys = k;
                w.dirty = true;
            }
        }
        if wl {
            // WouldBlock just means another reader got there first.
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                r => drop(r?),
            }
        } else {
            drop(guard);
        }
        if hy {
            let mut chunk = [0u8; 4096];
            loop {
                match events.read(&mut chunk) {
                    Ok(0) => return Ok(()), // Hyprland exited
                    Ok(n) => ev.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Err(e.into()),
                }
            }
            let reloaded = ev
                .split(|&c| c == b'\n')
                .any(|l| l.starts_with(b"configreloaded>>"));
            ev.drain(..ev.iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1));
            if reloaded {
                let (g, t) = (read_binds(&dir), theme::Theme::load());
                if g != w.groups || t != w.theme {
                    (w.groups, w.theme) = (g, t);
                    w.dirty = true;
                }
            }
        }
    }
}

/// The wallpaper layer: full screen, under everything, clicks fall through.
fn new_layer(c: &CompositorState, shell: &LayerShell, qh: &QueueHandle<Wall>) -> LayerSurface {
    let layer = shell.create_layer_surface(
        qh,
        c.create_surface(qh),
        Layer::Background,
        Some("backdrop"),
        None,
    );
    layer.set_anchor(Anchor::all());
    layer.set_size(0, 0);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    if let Ok(r) = Region::new(c) {
        layer.wl_surface().set_input_region(Some(r.wl_region()));
    }
    layer.commit();
    layer
}

impl Wall {
    /// Open the layer again after its screen went away (unplugged, or woken from
    /// sleep and re-added): on another screen now, or on the next one to appear.
    fn reopen(&mut self, qh: &QueueHandle<Self>) {
        self.lost = self.output.outputs().next().is_none();
        if !self.lost {
            self.layer = new_layer(&self.compositor, &self.shell, qh);
            self.sc = self.scaler.surface(self.layer.wl_surface(), qh);
            self.size = (0, 0);
        }
    }

    fn draw(&mut self) -> Res<()> {
        self.dirty = false;
        let s = self.sc.get();
        let (pw, ph) = self.sc.px(self.size.0 as i32, self.size.1 as i32);
        // One buffer sized to the output (~20 MB at 3440x1440), freed once the
        // compositor has the frame: the wallpaper then costs its texture only.
        let (buffer, buf) = self
            .pool
            .buffer(&self.shm, pw, ph, wl_shm::Format::Xrgb8888)?;
        paint::paint(
            &mut draw::Canvas {
                buf,
                w: pw as usize,
                h: ph as usize,
            },
            &self.fonts,
            &self.theme,
            &self.groups,
            BAR * s,
            self.keys,
        );
        let surface = self.layer.wl_surface();
        if let Ok(r) = Region::new(&self.compositor) {
            r.add(0, 0, self.size.0 as i32, self.size.1 as i32);
            surface.set_opaque_region(Some(r.wl_region()));
        }
        self.sc.set(surface, self.size.0 as i32, self.size.1 as i32);
        surface.damage_buffer(0, 0, pw, ph);
        buffer.attach_to(surface)?;
        self.layer.commit();
        self.pool.shown(buffer);
        Ok(())
    }
}

impl ink::scale::Scaled for Wall {
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {
        self.dirty = self.size.0 > 0;
    }
}

impl CompositorHandler for Wall {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        f: i32,
    ) {
        self.sc.whole(f);
        self.dirty = self.size.0 > 0;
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

impl OutputHandler for Wall {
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

impl LayerShellHandler for Wall {
    fn closed(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &LayerSurface) {
        self.reopen(qh);
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        cfg: LayerSurfaceConfigure,
        _: u32,
    ) {
        let size = (cfg.new_size.0.max(1), cfg.new_size.1.max(1));
        if size != self.size {
            self.size = size;
            self.dirty = true;
        }
    }
}

impl ShmHandler for Wall {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Wall {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_registry!(Wall);
smithay_client_toolkit::delegate_dispatch2!(Wall);
