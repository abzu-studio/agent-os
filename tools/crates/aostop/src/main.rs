//! `aostop`: the Agent OS task manager.
//!
//! A module: a window on the shared modules workspace (Super+`), filling
//! whatever tile it gets. Single-threaded: it blocks in
//! poll(2) on the Wayland socket. It samples /proc (and the GPU) once a second,
//! and only while it is on screen: every redraw asks for a frame callback, and
//! the compositor sends none to a hidden window, so hidden it sleeps in poll
//! with no timer at all. Animations are paced by the same callbacks.

use aoskit::draw;
mod gpu;
mod plot;
mod sys;
use aoskit::theme;
mod ui;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use aoskit::Spring;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Signal, kill_process};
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
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};

use ui::{Hit, Kind};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const SAMPLE: Duration = Duration::from_secs(1);
/// Floating (no size from the compositor), the window opens at this size.
const SIZE: (i32, i32) = (1180, 780);

const HELP: &str = "\
usage: aostop [--preview FILE.ppm | --feed | --version]

Agent OS task manager: CPU, memory, GPU and processes.
Click a graph to list processes by that resource (Esc goes back), a row to
select it, kill to stop it (again: kill -9).
Keys: Up/Down select, Delete ends the selected process, Esc closes.
  --preview FILE   render the view to a PPM image (no Wayland needed)
  --feed           print the numbers as one JSON line a second (aospad's task tab)
";

fn main() -> ExitCode {
    aoskit::log_panics("aostop");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "aostop.ppm".into())),
        Some("--feed") => feed(),
        Some("-V" | "--version") => {
            println!("aostop {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("aostop: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What is measured and how it is shown, apart from the Wayland plumbing.
struct State {
    sys: sys::Sys,
    gpu: Option<(gpu::Src, gpu::Gpu)>,
    gpu_hist: sys::Hist,
    agent_gpu: sys::Hist,
    /// Total watts over the last minute, scaled by the highest seen.
    power_hist: sys::Hist,
    power_max: f32,
    order: Vec<usize>,
    /// The opened resource, or the overview of graphs.
    open: Option<Kind>,
    scroll: usize,
    sel: Option<i32>,
    ending: Option<i32>,
    status: String,
    theme: theme::Theme,
    font: FontVec,
}

impl State {
    fn new() -> Res<Self> {
        let mut s = State {
            sys: sys::Sys::new(),
            gpu: gpu::Src::detect(),
            gpu_hist: Default::default(),
            agent_gpu: Default::default(),
            power_hist: Default::default(),
            power_max: 100.0,
            order: Vec::new(),
            open: None,
            scroll: 0,
            sel: None,
            ending: None,
            status: String::new(),
            theme: theme::Theme::load(),
            font: aoskit::font("").ok_or("no font found")?,
        };
        s.sample();
        Ok(s)
    }

    fn sample(&mut self) {
        sample(&mut self.sys, &mut self.gpu);
        if let Some((_, g)) = &self.gpu {
            self.gpu_hist.push(g.util);
            self.agent_gpu.push(g.agent);
        }
        let gw = self.gpu.as_ref().and_then(|g| g.1.watts);
        if self.sys.watts.is_some() || gw.is_some() {
            let w = self.sys.watts.unwrap_or(0.0) + gw.unwrap_or(0.0);
            self.power_max = self.power_max.max(w);
            self.power_hist.push(w / self.power_max);
        }
        let alive = |pid: Option<i32>| pid.filter(|&p| self.sys.procs.iter().any(|q| q.pid == p));
        (self.sel, self.ending) = (alive(self.sel), alive(self.ending));
        self.reorder();
    }

    fn reorder(&mut self) {
        let p = &self.sys.procs;
        self.order = (0..p.len()).collect();
        match self.open {
            None => self.order.clear(),
            Some(Kind::Cpu) => self.order.sort_by(|&a, &b| p[b].cpu.total_cmp(&p[a].cpu)),
            Some(Kind::Mem) => self.order.sort_by_key(|&i| std::cmp::Reverse(p[i].mem)),
            Some(Kind::Gpu) => self.order.sort_by_key(|&i| std::cmp::Reverse(p[i].gpu)),
        }
    }

    /// SIGTERM, or SIGKILL when it was already asked to stop.
    fn end(&mut self, pid: i32) {
        let force = self.ending == Some(pid);
        let sig = if force { Signal::KILL } else { Signal::TERM };
        let name = self
            .sys
            .procs
            .iter()
            .find(|p| p.pid == pid)
            .map_or("", |p| p.name.as_str());
        self.status = match Pid::from_raw(pid).map(|p| kill_process(p, sig)) {
            Some(Err(rustix::io::Errno::PERM)) => format!("{name} belongs to another user"),
            Some(Err(e)) => format!("Could not end {name}: {e}"),
            _ => {
                self.ending = Some(pid);
                String::new()
            }
        };
    }

    fn view<'a>(
        &'a self,
        (w, h): (f32, f32),
        scale: f32,
        rows: (usize, Option<Hit>, f32),
    ) -> ui::View<'a> {
        ui::View {
            sys: &self.sys,
            gpu: self
                .gpu
                .as_ref()
                .map(|g| (&g.1, &self.gpu_hist, &self.agent_gpu)),
            power: &self.power_hist,
            t: &self.theme,
            font: &self.font,
            scale,
            w,
            h,
            hover: rows.1,
            open: self.open,
            order: &self.order,
            scroll: rows.0,
            sel: self.sel,
            sel_at: rows.2,
            ending: self.ending,
            status: &self.status,
        }
    }
}

/// One sample of everything: /proc, then the GPU, its memory per process and
/// the agents' share of it.
fn sample(sys: &mut sys::Sys, gpu: &mut Option<(gpu::Src, gpu::Gpu)>) {
    sys.sample();
    if let Some((src, g)) = gpu {
        src.sample(g);
        for &(pid, b) in &g.procs {
            if let Some(p) = sys.procs.iter_mut().find(|p| p.pid == pid) {
                p.gpu = b;
            }
        }
        let pids: Vec<i32> = sys
            .procs
            .iter()
            .filter(|p| p.agent)
            .map(|p| p.pid)
            .collect();
        g.agent = if pids.is_empty() {
            0.0
        } else {
            src.busy(&pids).min(g.util)
        };
    }
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    bufs: [Option<Buffer>; 2],
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Shift held (Shift+Tab steps back).
    shift: bool,

    s: State,
    scale: i32,
    size: (i32, i32),
    configured: bool,
    dirty: bool,
    exit: bool,
    /// The last redraw's frame callback came: the window is on screen.
    shown: bool,
    drawn: Instant,
    next: Instant,

    hits: Vec<(ui::Rect, Hit)>,
    hover: Option<Hit>,
    /// The screen reader's view (module a11y, screen reader on).
    reader: Option<aoskit::reader::Reader>,
    pos: (f32, f32),
    rows: usize,
    /// Markers: the selection's row (NaN while there is none) and the
    /// row it wants to be on.
    sel_at: Spring,
    want: Option<f32>,
    tick: Instant,
}

fn run() -> Res<()> {
    let s = State::new()?;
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
    window.set_app_id("aostop");
    window.set_title("Task Manager");
    window.commit();

    let now = Instant::now();
    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new((SIZE.0 * SIZE.1 * 4) as usize, &shm)?,
        compositor,
        shm,
        window,
        bufs: [None, None],
        pointer: None,
        keyboard: None,
        shift: false,
        s,
        scale: 1,
        size: SIZE,
        configured: false,
        dirty: true,
        exit: false,
        shown: true,
        drawn: now,
        next: now + SAMPLE,
        hits: Vec::new(),
        hover: None,
        reader: aoskit::reader::Reader::new("Task manager"),
        pos: (0.0, 0.0),
        rows: 0,
        sel_at: Spring {
            x: f32::NAN,
            v: 0.0,
        },
        want: None,
        tick: now,
    };

    let watch = aoskit::ThemeWatch::new()?;
    while !app.exit {
        queue.dispatch_pending(&mut app)?;
        let now = Instant::now();
        if app.shown && now >= app.next {
            app.s.sample();
            app.next = now + SAMPLE;
            app.dirty = true;
        }
        if app.shown && app.configured {
            app.step();
            if app.dirty {
                app.draw(&qh);
            }
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (th, rd) = {
            let fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            if let Some(r) = &app.reader {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
            }
            // On screen and idle: wake for the next sample. Waiting for a frame
            // (animating, or hidden): only the compositor wakes us.
            let wait = (app.shown && !app.dirty).then(|| {
                let d = app.next.saturating_duration_since(Instant::now());
                Timespec {
                    tv_sec: d.as_secs() as i64,
                    tv_nsec: d.subsec_nanos() as i64,
                }
            });
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(1), r(2))
        };
        if rd {
            app.ask();
        }
        if th && watch.fired() {
            app.s.theme = theme::Theme::load();
            aoskit::reader::sync(&mut app.reader, "Task manager");
            app.dirty = true;
        }
        if let Err(e) = guard.read() {
            use smithay_client_toolkit::reexports::client::backend::WaylandError;
            if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock) {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

impl App {
    /// Glide the markers toward the last layout's places (the kit's MOVE spring).
    fn step(&mut self) {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        let (o, z) = aoskit::MOVE;
        let mut moving = false;
        if let Some(t) = self.want {
            moving |= self.sel_at.step(t, o, z, dt);
        }
        self.dirty |= moving;
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let s = self.scale.max(1);
        let (w, h) = (self.size.0 * s, self.size.1 * s);
        let stride = w * 4;
        let z = self.zoom();
        let rows = (self.clamp_scroll(), self.hover, self.sel_at.x);
        // Two buffers at most, taken in turn: one the compositor holds, one to
        // paint. A wrong-sized one is replaced; with both held, wait for a frame.
        let fits = |b: &Option<Buffer>| {
            b.as_ref()
                .is_some_and(|b| b.height() == h && b.stride() == stride)
        };
        let i = match (0..2).find(|&i| {
            fits(&self.bufs[i])
                && self.bufs[i]
                    .as_mut()
                    .is_some_and(|b| b.canvas(&mut self.pool).is_some())
        }) {
            Some(i) => i,
            None => {
                let Some(i) = (0..2).find(|&i| !fits(&self.bufs[i])) else {
                    return;
                };
                self.bufs[i] = None;
                let Ok((b, _)) = self
                    .pool
                    .create_buffer(w, h, stride, wl_shm::Format::Argb8888)
                else {
                    eprintln!("aostop: could not allocate a {w}x{h} buffer");
                    return;
                };
                self.bufs[i] = Some(b);
                i
            }
        };
        let Some(canvas) = self.bufs[i].as_mut().and_then(|b| b.canvas(&mut self.pool)) else {
            return;
        };
        // Real scale: the view grows with its tile (1x at 1500 px wide, up to
        // 1.5x), so it stays readable full-width on a big screen.
        let (lw, lh) = (self.size.0 as f32 / z, self.size.1 as f32 / z);
        let v = self.s.view((lw, lh), s as f32 * z, rows);
        if self.reader.is_some() {
            aoskit::reader::record();
        }
        let l = ui::paint(
            &mut draw::Canvas {
                buf: canvas,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        self.hits = l.hits;
        self.rows = l.rows;
        if let Some(r) = &mut self.reader {
            r.show(&self.hits, s as f32 * z, self.hover);
        }
        // The marker lands without gliding where a selection appears.
        if l.sel.is_none() || self.sel_at.x.is_nan() {
            self.sel_at = Spring {
                x: l.sel.unwrap_or(f32::NAN),
                v: 0.0,
            };
        }
        self.want = l.sel;
        self.dirty = false;

        let surface = self.window.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        surface.frame(
            qh,
            smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
        );
        if let Some(b) = &self.bufs[i]
            && b.attach_to(surface).is_ok()
        {
            surface.commit();
            self.shown = false;
            self.drawn = Instant::now();
        }
    }

    fn zoom(&self) -> f32 {
        (self.size.0 as f32 / 1200.0).clamp(1.25, 1.6) * aoskit::a11y::text()
    }

    fn clamp_scroll(&mut self) -> usize {
        self.s.scroll = self
            .s
            .scroll
            .min(self.s.order.len().saturating_sub(self.rows.max(1)));
        self.s.scroll
    }

    /// Move the selection by `d` rows, keeping it in view.
    fn select(&mut self, d: isize) {
        let o = &self.s.order;
        if o.is_empty() {
            return;
        }
        let at = self
            .s
            .sel
            .and_then(|p| o.iter().position(|&i| self.s.sys.procs[i].pid == p));
        let k = at
            .map_or(self.s.scroll as isize, |k| k as isize + d)
            .clamp(0, o.len() as isize - 1) as usize;
        self.s.sel = Some(self.s.sys.procs[o[k]].pid);
        if k < self.s.scroll {
            self.s.scroll = k;
        } else if k >= self.s.scroll + self.rows {
            self.s.scroll = k + 1 - self.rows.max(1);
        }
        self.dirty = true;
    }

    fn open(&mut self, r: Option<Kind>) {
        (self.s.open, self.s.scroll, self.s.sel) = (r, 0, None);
        self.s.reorder();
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
            if let Some(r) = self.hits.iter().find(|x| x.1 == h).filter(|_| press) {
                self.pos = aoskit::keys::centre(r.0);
                self.press();
            }
        }
    }

    fn press(&mut self) {
        let Some(h) = ui::hit(&self.hits, self.pos.0, self.pos.1) else {
            return;
        };
        self.s.status.clear();
        match h {
            Hit::Open(r) => self.open(Some(r)),
            Hit::Back => self.open(None),
            Hit::Row(p) => self.s.sel = Some(p),
            Hit::End(p) => self.s.end(p),
        }
        self.dirty = true;
    }

    fn motion(&mut self, conn: &Connection) {
        let h = ui::hit(&self.hits, self.pos.0, self.pos.1);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
            if let Some(p) = &self.pointer {
                let icon = if matches!(h, Some(Hit::Open(_) | Hit::Back | Hit::End(_))) {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                let _ = p.set_cursor(conn, icon);
            }
        }
    }
}

/// The numbers aospad's task tab shows, one JSON line a second, until stdout
/// closes: no window, no font, the same counters (RAPL through the setgid
/// group, the GPU through NVML or sysfs). Processes: the top 30 by CPU, by
/// memory and by VRAM, and every agent process, as `[pid, name, cpu, mem,
/// vram, agent 0|1]`; `agent` is the agents' `[cpu, mem]`.
fn feed() -> Res<()> {
    use std::io::Write;
    let (mut sys, mut gpu) = (sys::Sys::new(), gpu::Src::detect());
    let mut out = std::io::stdout().lock();
    loop {
        sample(&mut sys, &mut gpu);
        let mut g = String::from("null");
        if let Some((_, gg)) = &gpu {
            g = format!(
                r#"{{"name":{},"util":{:.3},"agent":{:.3},"vram":[{},{}],"temp":{},"w":{}}}"#,
                js(&gg.name),
                gg.util,
                gg.agent,
                gg.vram.0,
                gg.vram.1,
                num(gg.temp),
                num(gg.watts)
            );
        }
        let gw = gpu.as_ref().and_then(|g| g.1.watts);
        let w = (sys.watts.is_some() || gw.is_some())
            .then(|| sys.watts.unwrap_or(0.0) + gw.unwrap_or(0.0));
        let p = &sys.procs;
        let mut keep = vec![false; p.len()];
        let mut o: Vec<usize> = (0..p.len()).collect();
        for k in 0..3 {
            o.sort_by(|&a, &b| match k {
                0 => p[b].cpu.total_cmp(&p[a].cpu),
                1 => p[b].mem.cmp(&p[a].mem),
                _ => p[b].gpu.cmp(&p[a].gpu),
            });
            for &i in o.iter().take(30).filter(|&&i| k < 2 || p[i].gpu > 0) {
                keep[i] = true;
            }
        }
        for (k, p) in keep.iter_mut().zip(p) {
            *k |= p.agent;
        }
        let procs: Vec<String> = (0..p.len())
            .filter(|&i| keep[i])
            .map(|i| {
                format!(
                    "[{},{},{:.4},{},{},{}]",
                    p[i].pid,
                    js(&p[i].name),
                    p[i].cpu,
                    p[i].mem,
                    p[i].gpu,
                    p[i].agent as u8
                )
            })
            .collect();
        let cores: Vec<String> = sys.cores.iter().map(|c| format!("{c:.3}")).collect();
        writeln!(
            out,
            r#"{{"cpu":{:.3},"agent":[{:.3},{}],"cores":[{}],"temp":{},"load":{:.2},"boot":{},"mem":[{},{}],"swap":[{},{}],"gpu":{g},"w":{},"p":[{}]}}"#,
            sys.cpu,
            sys.agent.0,
            sys.agent.1,
            cores.join(","),
            num(sys.temp),
            sys.load,
            num(sys.boot),
            sys.mem.0,
            sys.mem.1,
            sys.swap.0,
            sys.swap.1,
            num(w),
            procs.join(",")
        )?;
        out.flush()?;
        std::thread::sleep(SAMPLE);
    }
}

fn num(v: Option<f32>) -> String {
    v.map_or("null".into(), |v| format!("{v:.1}"))
}

/// A JSON string literal.
fn js(s: &str) -> String {
    let mut o = String::from('"');
    for ch in s.chars() {
        match ch {
            '"' | '\\' => o.extend(['\\', ch]),
            c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// Render a demo machine (fixed sample numbers and processes) to a PPM file,
/// for checking the look and for the docs.
fn preview(out: &str) -> Res<()> {
    let mut s = State::new()?;
    s.gpu = None;
    let wave =
        |k: f32, a: f32, b: f32| (a + b * (k / 5.0).sin() + 0.06 * (k * 1.3).sin()).clamp(0.0, 1.0);
    for k in 0..sys::HIST {
        let k = k as f32;
        s.sys.cpu_hist.push(wave(k, 0.38, 0.16));
        s.sys.agent_cpu.push(wave(k + 7.0, 0.14, 0.09));
        s.sys.mem_hist.push(0.33 + 0.0015 * k);
        s.sys.agent_mem.push(0.08);
        s.gpu_hist.push(wave(k + 2.0, 0.62, 0.22));
        s.agent_gpu.push(wave(k + 9.0, 0.08, 0.06));
        s.power_hist.push(wave(k + 4.0, 0.5, 0.2));
    }
    let x = &mut s.sys;
    x.cpu = 0.41;
    x.cores = (0..16).map(|i| wave(i as f32 * 3.0, 0.4, 0.3)).collect();
    (x.temp, x.watts, x.load, x.uptime, x.boot) =
        (Some(58.0), Some(74.0), 3.2, 3 * 3600 + 1260, Some(9.4));
    (x.mem, x.swap) = ((11_400 << 20, 32 << 30), (0, 8 << 30));
    x.agent = (0.17, 2_660 << 20);
    x.rapl = ["package"]
        .into_iter()
        .filter_map(sys::Zone::named)
        .collect();
    // Agents: two agents and what they started (a build, a language server).
    x.procs = [
        ("starfall", 0.21, 5_100, 5_300, false),
        ("cargo", 0.11, 900, 0, true),
        ("brave", 0.06, 1_900, 320, false),
        ("rust-analyzer", 0.03, 1_200, 0, true),
        ("claude", 0.02, 350, 0, true),
        ("Hyprland", 0.02, 180, 140, false),
        ("codex", 0.01, 210, 0, true),
        ("mpv", 0.01, 120, 0, false),
        ("kitty", 0.01, 90, 60, false),
        ("pipewire", 0.01, 40, 0, false),
        ("wireplumber", 0.002, 30, 0, false),
        ("aosmix", 0.005, 12, 0, false),
    ]
    .iter()
    .zip(2_000..)
    .map(|(&(name, cpu, mem, gpu, agent), pid)| sys::Proc {
        pid,
        name: name.into(),
        cpu,
        mem: mem << 20,
        gpu: gpu << 20,
        agent,
    })
    .collect();
    let g = gpu::Gpu {
        name: "RTX 4070".into(),
        util: 0.64,
        vram: (5_800 << 20, 12 << 30),
        temp: Some(61.0),
        watts: Some(168.0),
        procs: Vec::new(),
        agent: 0.09,
    };
    let s2 = 2.0;
    // AOSTOP_SIZE=WxH: another tile shape; AOSTOP_OPEN=cpu|mem|gpu: a list.
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let (lw, lh) = env("AOSTOP_SIZE")
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((SIZE.0 as f32, SIZE.1 as f32));
    s.open = match env("AOSTOP_OPEN").as_str() {
        "cpu" => Some(Kind::Cpu),
        "mem" => Some(Kind::Mem),
        "gpu" => Some(Kind::Gpu),
        _ => None,
    };
    s.reorder();
    let (hist, ahist) = if s.gpu.is_none() {
        (
            std::mem::take(&mut s.gpu_hist),
            std::mem::take(&mut s.agent_gpu),
        )
    } else {
        Default::default()
    };
    s.sel = s.order.get(1).map(|&i| s.sys.procs[i].pid);
    let mut v = s.view((lw, lh), s2, (0, s.sel.map(Hit::End), f32::NAN));
    if v.gpu.is_none() {
        v.gpu = Some((&g, &hist, &ahist));
    }
    let (w, h) = ((lw * s2) as usize, (lh * s2) as usize);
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
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.shown = true;
        // A late frame means it was hidden: catch up now.
        if self.drawn.elapsed() > SAMPLE * 2 {
            self.next = Instant::now();
            self.tick = Instant::now();
        }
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
        // Tiled, the compositor sizes it; floating, it keeps its own size.
        let d = |v: Option<std::num::NonZeroU32>, d: i32| v.map_or(d, |v| v.get() as i32);
        self.size = (d(c.new_size.0, self.size.0), d(c.new_size.1, self.size.1));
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

/// Raw keyboard without xkbcommon: only a few fixed keys (evdev codes). The
/// arrows pick a process; Tab moves between the graphs and Back
/// ([`aoskit::keys`]), Enter or Space opens the one with focus.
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
        match ev {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                app.shift = aoskit::keys::shift(mods_depressed);
            }
            wl_keyboard::Event::Enter { .. } | wl_keyboard::Event::Leave { .. } => {
                let on = matches!(ev, wl_keyboard::Event::Enter { .. });
                if let Some(r) = &mut app.reader {
                    r.focus(on);
                }
            }
            _ => {}
        }
        let wl_keyboard::Event::Key {
            key,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = ev
        else {
            return;
        };
        let page = app.rows.max(1) as isize;
        match key {
            15 => {
                // Tab: the graphs and Back, not the rows (the arrows have those).
                let d = if app.shift { -1 } else { 1 };
                let at = app.hits.iter().map(|x| x.1);
                let at = at.filter(|h| matches!(h, Hit::Open(_) | Hit::Back));
                app.hover = aoskit::keys::cycle(at, app.hover, d);
                app.dirty = true;
            }
            28 | 57 | 96 => {
                if let Some(r) = app.hits.iter().find(|x| Some(x.1) == app.hover) {
                    app.pos = aoskit::keys::centre(r.0);
                    app.press();
                }
            }
            1 if app.s.open.is_some() => app.open(None), // Esc: back
            1 => app.exit = true,
            103 => app.select(-1),    // Up
            108 => app.select(1),     // Down
            104 => app.select(-page), // Page Up
            109 => app.select(page),  // Page Down
            111 => {
                // Delete
                if let Some(p) = app.s.sel {
                    app.s.end(p);
                    app.dirty = true;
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
            let z = self.zoom();
            self.pos = (ev.position.0 as f32 / z, ev.position.1 as f32 / z);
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
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.discrete != 0 {
                        vertical.discrete as f64 * 3.0
                    } else {
                        vertical.absolute / ui::ROW as f64
                    };
                    self.s.scroll = (self.s.scroll as isize + d.round() as isize).max(0) as usize;
                    self.dirty = true;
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
