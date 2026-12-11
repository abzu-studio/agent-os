//! `aospal`: the Agent OS command palette (Super+K; Super+R opens it on apps).
//!
//! One box for apps, open windows, settings, keybinds, files and "ask
//! your agent". A glass overlay near the top of the focused screen that takes the
//! keyboard until it runs something or Esc closes it; nothing stays running.
//! Single-threaded: it blocks in poll(2) on the Wayland socket.
//!
//! Keybinds run by being pressed: after the palette closes, a short-lived
//! virtual keyboard sends the combo, so Hyprland runs the bind as if typed.

#[allow(dead_code)]
#[path = "../../keywall/src/binds.rs"]
mod binds;
use aosglass::draw;
mod items;
use aosglass::theme;

use std::fs::File;
use std::io::{Read, Seek};
use std::os::fd::AsFd;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use aosglass::Spring;
use draw::{Canvas, Rgba, text_width};
use items::{Item, Kind, TABS};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay_client_toolkit::reexports::client::{
    Connection, Proxy, QueueHandle, WEnum,
    globals::{GlobalList, registry_queue_init},
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use smithay_client_toolkit::reexports::protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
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
        pointer::{BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler},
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
use xkbcommon::xkb::{self, Keysym};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: aospal [apps | --list | --run ID | --preview FILE.ppm | --version]

Agent OS command palette: apps, windows, settings, keybinds, files, and ask
your AI agent. Type to search, Enter runs, Tab switches the filter, Esc closes.
  apps            open on the Apps filter (the app launcher)
  --list          print every item as JSON lines (for the companion app)
  --run ID        run one item by its id from --list
  --preview FILE  render the palette with sample items to a PPM image
";

/// Layout, in logical pixels: width, the search row, a result row, rows shown.
const W: f32 = 760.0;
const TOP: f32 = 64.0;
const ROW: f32 = 48.0;
const ROWS: usize = 9;
const PAD: f32 = 12.0;
const H: f32 = TOP + ROW * ROWS as f32 + PAD;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(None),
        Some("apps") => run(Some(Kind::App)),
        Some("--list") => {
            let mut v = items::all();
            v.extend(items::files(""));
            // The companion app asks with this row's title and id prefix.
            v.extend(items::ask(""));
            print!("{}", items::json(&v));
            Ok(())
        }
        Some("--run") => run_id(&args.next().unwrap_or_default()),
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "aospal.ppm".into())),
        Some("-V" | "--version") => {
            println!("aospal {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("aospal: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--run ID`: what the companion app sends. A keybind still needs Wayland.
fn run_id(id: &str) -> Res<()> {
    let Some((mods, key)) = items::run(id)? else {
        return Ok(());
    };
    let (mut app, mut queue, _) = App::new(None)?;
    let qh = queue.handle();
    for _ in 0..3 {
        if app.keymap.is_some() {
            break;
        }
        queue.roundtrip(&mut app)?;
    }
    app.press(&qh, mods, &key)
        .ok_or("no keyboard to press it with")?;
    queue.roundtrip(&mut app)?;
    Ok(())
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    vkm: Option<ZwpVirtualKeyboardManagerV1>,
    layer: Option<LayerSurface>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    /// The compositor's keymap: its file (handed on to the virtual keyboard),
    /// size, and compiled state.
    keymap: Option<(File, u32, xkb::State)>,
    /// (rate per second, delay) from the compositor; a held key and when it next repeats.
    rate: (u32, u32),
    held: Option<(xkb::Keycode, Instant)>,

    items: Vec<Item>,
    recent: Vec<Item>,
    used: items::History,
    query: String,
    tab: usize,
    /// The shown results, as copies (files and "ask" are built per query).
    found: Vec<Item>,
    sel: usize,
    top: usize,
    /// The selection's and the filter marker's glide (the kit's MOVE spring).
    sel_at: Spring,
    tab_at: Spring,
    tick: Instant,

    theme: theme::Theme,
    font: FontVec,
    scale: i32,
    configured: bool,
    dirty: bool,
    exit: bool,
    pos: (f32, f32),
    /// A keybind to press once the palette is gone.
    then_press: Option<(u32, String)>,
}

impl App {
    fn new(
        tab: Option<Kind>,
    ) -> Res<(
        Self,
        smithay_client_toolkit::reexports::client::EventQueue<Self>,
        GlobalList,
    )> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
        let (globals, queue) = registry_queue_init(&conn)?;
        let qh = queue.handle();
        let compositor = CompositorState::bind(&globals, &qh)?;
        let shm = Shm::bind(&globals, &qh)?;
        let tab = TABS.iter().position(|t| t.0 == tab).unwrap_or(0);
        let app = App {
            registry: RegistryState::new(&globals),
            seat: SeatState::new(&globals, &qh),
            output: OutputState::new(&globals, &qh),
            pool: SlotPool::new((W * H * 4.0) as usize, &shm)?,
            vkm: globals.bind(&qh, 1..=1, Vk).ok(),
            compositor,
            shm,
            layer: None,
            keyboard: None,
            pointer: None,
            keymap: None,
            rate: (25, 600),
            held: None,
            items: Vec::new(),
            recent: Vec::new(),
            used: items::History::default(),
            query: String::new(),
            tab,
            found: Vec::new(),
            sel: 0,
            top: 0,
            sel_at: Spring::default(),
            tab_at: Spring {
                x: tab as f32,
                v: 0.0,
            },
            tick: Instant::now(),
            theme: theme::Theme::load(),
            font: load_font().ok_or("no font found (fc-match sans-serif)")?,
            scale: 1,
            configured: false,
            dirty: true,
            exit: false,
            pos: (0.0, 0.0),
            then_press: None,
        };
        Ok((app, queue, globals))
    }

    /// Rebuild the results for the query and filter.
    fn refresh(&mut self) {
        let (kind, q) = (TABS[self.tab].0, self.query.trim());
        let path = q.starts_with(['/', '~']);
        let mut pool: Vec<Item> = Vec::new();
        if !path {
            pool.extend(self.items.iter().cloned());
        }
        if matches!(kind, None | Some(Kind::File)) {
            if path {
                pool.extend(items::files(q));
            } else {
                pool.extend(self.recent.iter().cloned());
            }
        }
        // A typed path lists its folder as is, not ranked by name.
        let q = if path {
            q.rsplit('/').next().unwrap_or("")
        } else {
            q
        };
        self.found = items::search(&pool, q, kind, &self.used)
            .into_iter()
            .cloned()
            .collect();
        if kind.is_none() && !self.query.trim().is_empty() {
            self.found.extend(items::ask(self.query.trim()));
        }
        self.sel = 0;
        self.top = 0;
        self.dirty = true;
    }

    fn select(&mut self, i: isize) {
        let n = self.found.len() as isize;
        if n == 0 {
            return;
        }
        self.sel = i.clamp(0, n - 1) as usize;
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + ROWS {
            self.top = self.sel + 1 - ROWS;
        }
        self.dirty = true;
    }

    fn activate(&mut self, i: usize) {
        let Some(it) = self.found.get(i) else { return };
        match items::run(&it.id) {
            Ok(k) => self.then_press = k,
            Err(e) => eprintln!("aospal: {}: {e}", it.title),
        }
        self.exit = true;
    }

    fn key(&mut self, kc: xkb::Keycode) {
        let Some((_, _, st)) = &self.keymap else {
            return;
        };
        let sym = st.key_get_one_sym(kc);
        let ctrl = st.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE);
        let text = st.key_get_utf8(kc);
        let page = ROWS as isize - 1;
        let s = self.sel as isize;
        match sym {
            Keysym::Escape => self.exit = true,
            Keysym::Return | Keysym::KP_Enter => self.activate(self.sel),
            Keysym::Up | Keysym::KP_Up => self.select(s - 1),
            Keysym::Down | Keysym::KP_Down => self.select(s + 1),
            Keysym::Page_Up => self.select(s - page),
            Keysym::Page_Down => self.select(s + page),
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let back = sym == Keysym::ISO_Left_Tab;
                self.tab = (self.tab + if back { TABS.len() - 1 } else { 1 }) % TABS.len();
                self.refresh();
            }
            Keysym::BackSpace if ctrl => self.word(),
            Keysym::BackSpace => {
                self.query.pop();
                self.refresh();
            }
            Keysym::p if ctrl => self.select(s - 1),
            Keysym::n if ctrl => self.select(s + 1),
            Keysym::w if ctrl => self.word(),
            Keysym::u if ctrl => {
                self.query.clear();
                self.refresh();
            }
            _ if !ctrl && !text.is_empty() && !text.chars().any(char::is_control) => {
                self.query.push_str(&text);
                self.refresh();
            }
            _ => {}
        }
    }

    /// Delete the last word.
    fn word(&mut self) {
        let t = self.query.trim_end_matches([' ', '/']);
        let cut = t.rfind([' ', '/']).map_or(0, |i| i + 1);
        self.query.truncate(cut);
        self.refresh();
    }

    /// Glide the selection and filter marker. True while either moves.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        let (o, z) = aosglass::MOVE;
        let a = self.sel_at.step((self.sel - self.top) as f32, o, z, dt);
        let b = self.tab_at.step(self.tab as f32, o, z, dt);
        self.dirty |= a || b;
        a || b
    }

    /// Press `mods` + `key` on a virtual keyboard with the compositor's keymap.
    fn press(&self, qh: &QueueHandle<Self>, mods: u32, key: &str) -> Option<()> {
        let (file, size, st) = self.keymap.as_ref()?;
        let km = st.get_keymap();
        let sym = xkb::keysym_from_name(key, xkb::KEYSYM_CASE_INSENSITIVE);
        let mut code = None;
        km.key_for_each(|m, kc| {
            if code.is_none() && (0..2).any(|l| m.key_get_syms_by_level(kc, 0, l).contains(&sym)) {
                code = Some(kc.raw() - 8);
            }
        });
        let seat = self.seat.seats().next()?;
        let vk = self.vkm.as_ref()?.create_virtual_keyboard(&seat, qh, Vk);
        vk.keymap(xkb::KEYMAP_FORMAT_TEXT_V1, file.as_fd(), *size);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u32);
        vk.modifiers(mods, 0, 0, 0);
        vk.key(t, code?, 1);
        vk.key(t + 1, code?, 0);
        vk.modifiers(0, 0, 0, 0);
        vk.destroy();
        Some(())
    }

    fn draw(&mut self) {
        let Some(layer) = &self.layer else { return };
        if !self.configured {
            return;
        }
        let s = self.scale.max(1);
        let (w, h) = ((W as i32) * s, (H as i32) * s);
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("aospal: could not allocate a {w}x{h} buffer");
            return;
        };
        let mut c = Canvas {
            buf,
            w: w as usize,
            h: h as usize,
        };
        paint(
            &mut c,
            &View {
                t: &self.theme,
                font: &self.font,
                k: s as f32,
                query: &self.query,
                found: &self.found[self.top.min(self.found.len())..],
                sel_at: self.sel_at.x,
                tab_at: self.tab_at.x,
                tab: self.tab,
            },
        );
        self.dirty = false;
        let surface = layer.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            layer.commit();
        }
    }
}

fn run(tab: Option<Kind>) -> Res<()> {
    let (mut app, mut queue, globals) = App::new(tab)?;
    let qh = queue.handle();
    let shell = LayerShell::bind(&globals, &qh)?;
    let layer = shell.create_layer_surface(
        &qh,
        app.compositor.create_surface(&qh),
        Layer::Overlay,
        Some("aospal"),
        None,
    );
    layer.set_anchor(Anchor::TOP);
    layer.set_size(W as u32, H as u32);
    layer.set_margin(160, 0, 0, 0);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();
    app.layer = Some(layer);
    // Read what to search after the window is asked for, so it shows at once.
    app.items = items::all();
    app.recent = items::files("");
    app.used = items::History::load();
    app.refresh();

    let watch = aosglass::ThemeWatch::new()?;
    loop {
        queue.dispatch_pending(&mut app)?;
        // Esc or Enter may have come with its release in one read: act now.
        if app.exit {
            break;
        }
        let moving = app.step();
        if app.dirty {
            app.draw();
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        // Wake for the next animation frame, or the next key repeat.
        let mut wait = moving.then_some(Duration::from_millis(6));
        if let Some((_, at)) = app.held {
            let r = at.saturating_duration_since(Instant::now());
            wait = Some(wait.map_or(r, |w| w.min(r)));
        }
        let (wl, th) = {
            let fd = guard.connection_fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            let ts = wait.map(|w| Timespec {
                tv_sec: w.as_secs() as _,
                tv_nsec: w.subsec_nanos() as _,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if th && watch.fired() {
            app.theme = theme::Theme::load();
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
        if let Some((kc, at)) = app.held
            && at <= Instant::now()
        {
            app.held = Some((
                kc,
                at + Duration::from_millis(1000 / app.rate.0.max(1) as u64),
            ));
            app.key(kc);
        }
    }
    // Close first, so the keybind lands where focus returns.
    if let Some((mods, key)) = app.then_press.take() {
        app.layer = None;
        if let Some(k) = app.keyboard.take() {
            k.release();
        }
        queue.roundtrip(&mut app)?;
        app.press(&qh, mods, &key);
        queue.roundtrip(&mut app)?;
    }
    Ok(())
}

/// What one frame shows.
struct View<'a> {
    t: &'a theme::Theme,
    font: &'a FontVec,
    /// Pixels per logical pixel.
    k: f32,
    query: &'a str,
    /// The results from the first shown row on.
    found: &'a [Item],
    sel_at: f32,
    tab_at: f32,
    tab: usize,
}

/// Fit `s` into `max` logical px at `size`, ending in "…" when cut.
fn fit(font: &FontVec, size: f32, s: &str, max: f32) -> String {
    if text_width(font, size, s) <= max {
        return s.into();
    }
    let mut o: String = s.into();
    while o.pop().is_some() && text_width(font, size, &(o.clone() + "…")) > max {}
    o + "…"
}

/// Paint the palette: glass, the search row with its filters, the results
/// under a gliding glass selection. Square everywhere, no borders.
fn paint(c: &mut Canvas, v: &View) {
    let (t, k, f) = (v.t, v.k, v.font);
    let (pw, ph) = (c.w, c.h);
    c.glass(0, 0, pw, ph, Rgba::hex(t.bg, 0.9), 18.0 * k);
    let text = |c: &mut Canvas, size: f32, x: f32, cy: f32, s: &str, col: u32, a: f32| {
        c.text(f, size * k, x * k, cy * k, s, Rgba::hex(col, a))
    };

    // Filters, right-aligned, with a glass marker gliding to the active one.
    let fs = 13.0;
    let widths: Vec<f32> = TABS.iter().map(|t| text_width(f, fs, t.1) + 20.0).collect();
    let mut x = W - PAD - widths.iter().sum::<f32>();
    let filters = x;
    let at = |i: f32| -> (f32, f32) {
        let i0 = (i.floor() as usize).min(TABS.len() - 1);
        let i1 = (i0 + 1).min(TABS.len() - 1);
        let fr = i - i0 as f32;
        let x0: f32 = filters + widths[..i0].iter().sum::<f32>();
        let x1: f32 = filters + widths[..i1].iter().sum::<f32>();
        (
            x0 + (x1 - x0) * fr,
            widths[i0] + (widths[i1] - widths[i0]) * fr,
        )
    };
    let (mx, mw) = at(v.tab_at.clamp(0.0, (TABS.len() - 1) as f32));
    let l = aosglass::button((mx, TOP / 2.0 - 15.0, mw, 30.0), 0.0, 0.0, (t.text, 0.08));
    aosglass::lens(c.buf, pw, ph, k, &l, t.bg);
    for (i, tb) in TABS.iter().enumerate() {
        let on = i == v.tab;
        text(
            c,
            fs,
            x + 10.0,
            TOP / 2.0,
            tb.1,
            if on { t.text } else { t.dim },
            1.0,
        );
        x += widths[i];
    }

    // The query, or what to type.
    let qx = PAD + 10.0;
    let room = filters - qx - 16.0;
    if v.query.is_empty() {
        let hint = fit(f, 20.0, "Search, or ask your agent", room);
        text(c, 20.0, qx, TOP / 2.0, &hint, t.dim, 0.8);
        c.rect(
            qx * k,
            (TOP / 2.0 - 13.0) * k,
            2.0 * k,
            26.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
    } else {
        // Long queries show their end, where the typing is.
        let mut q = v.query;
        while text_width(f, 20.0, q) > room {
            let mut it = q.chars();
            it.next();
            q = it.as_str();
        }
        text(c, 20.0, qx, TOP / 2.0, q, t.text, 1.0);
        let cx = qx + text_width(f, 20.0, q) + 2.0;
        c.rect(
            cx * k,
            (TOP / 2.0 - 13.0) * k,
            2.0 * k,
            26.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
    }

    if v.found.is_empty() {
        text(c, 15.0, qx, TOP + ROW / 2.0, "Nothing matches", t.dim, 1.0);
        return;
    }
    // The selection: the kit's glass button, accent rising deep to bright.
    let sy = TOP + v.sel_at.clamp(0.0, (ROWS - 1) as f32) * ROW;
    let mut l = aosglass::button(
        (PAD, sy + 2.0, W - 2.0 * PAD, ROW - 4.0),
        0.0,
        0.0,
        (t.accent, 0.24),
    );
    (l.tint.0, l.tint_to) = (t.deep, t.accent);
    aosglass::lens(c.buf, pw, ph, k, &l, t.bg);

    for (r, it) in v.found.iter().take(ROWS).enumerate() {
        let cy = TOP + r as f32 * ROW + ROW / 2.0;
        // Right: a keybind's combo, or what kind of thing this is.
        let right = if it.hint.is_empty() {
            it.kind.name()
        } else {
            &it.hint
        };
        let rs = 12.5;
        let rw = text_width(f, rs, right);
        let accent = matches!(it.kind, Kind::Agent);
        text(
            c,
            rs,
            W - PAD - 14.0 - rw,
            cy,
            right,
            if accent { t.accent } else { t.dim },
            0.9,
        );
        let max = W - 2.0 * PAD - 44.0 - rw;
        let title = fit(f, 16.0, &it.title, max * 0.7);
        text(c, 16.0, qx, cy, &title, t.text, 1.0);
        let tw = text_width(f, 16.0, &title) + 12.0;
        if !it.sub.is_empty() && tw < max - 40.0 {
            let sub = fit(f, 13.5, &it.sub, max - tw);
            text(c, 13.5, qx + tw, cy + 1.0, &sub, t.dim, 0.85);
        }
    }
}

fn load_font() -> Option<FontVec> {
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
    .iter()
    .find_map(|p| FontVec::try_from_vec(std::fs::read(p).ok()?).ok())
}

/// Render the palette with sample results to a PPM file, for checking the look.
fn preview(out: &str) -> Res<()> {
    let it = |kind, t: &str, s: &str, h: &str| Item {
        kind,
        title: t.into(),
        sub: s.into(),
        extra: String::new(),
        hint: h.into(),
        id: String::new(),
    };
    let found = [
        it(Kind::App, "Terminal", "Use the command line", ""),
        it(
            Kind::Window,
            "README.md — agent-os",
            "kitty · workspace 2",
            "",
        ),
        it(Kind::Setting, "Theme: tokyo night", "Theme", ""),
        it(Kind::Key, "Open terminal", "", "Super + Q"),
        it(
            Kind::App,
            "Task Manager",
            "CPU, memory, GPU and processes",
            "",
        ),
        it(Kind::File, "notes.md", "~/Documents", ""),
        it(Kind::Agent, "Ask Claude", "te", "Claude"),
    ];
    let (t, font, k) = (theme::Theme::load(), load_font().ok_or("no font")?, 2.0);
    let (w, h) = ((W * k) as usize, (H * k) as usize);
    let mut buf = vec![0u8; w * h * 4];
    let sel = std::env::var("AOSPAL_SEL")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    paint(
        &mut Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &View {
            t: &t,
            font: &font,
            k,
            query: "te",
            found: &found,
            sel_at: sel,
            tab_at: 0.0,
            tab: 0,
        },
    );
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        for c in [2, 1, 0] {
            ppm.push((px[c] as u16 + 0x28 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
    }
    Ok(std::fs::write(out, ppm)?)
}

// ---- Wayland plumbing ----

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
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, Keys));
        }
        if cap == Capability::Pointer && self.pointer.is_none() && self.layer.is_some() {
            self.pointer = self.seat.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Keyboard
            && let Some(k) = self.keyboard.take()
        {
            k.release();
        }
        if cap == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            p.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

/// The keyboard, through xkbcommon: the user's layout, compose-free.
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
        use wl_keyboard::{Event, KeyState, KeymapFormat};
        match ev {
            Event::Keymap {
                format: WEnum::Value(KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                // Every client's fd shares one file offset: read from the start.
                let mut file = File::from(fd);
                let mut s = String::new();
                if file
                    .rewind()
                    .and_then(|_| file.read_to_string(&mut s))
                    .is_err()
                {
                    return;
                }
                let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                let s = s.trim_end_matches('\0').to_owned();
                app.keymap = xkb::Keymap::new_from_string(
                    &ctx,
                    s,
                    xkb::KEYMAP_FORMAT_TEXT_V1,
                    xkb::KEYMAP_COMPILE_NO_FLAGS,
                )
                .map(|km| (file, size, xkb::State::new(&km)));
            }
            Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some((_, _, st)) = &mut app.keymap {
                    st.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            Event::RepeatInfo { rate, delay } => {
                app.rate = (rate.max(0) as u32, delay.max(0) as u32)
            }
            Event::Key { key, state, .. } => {
                let kc = xkb::Keycode::new(key + 8);
                if state == WEnum::Value(KeyState::Pressed) {
                    let repeats = app.rate.0 > 0
                        && app
                            .keymap
                            .as_ref()
                            .is_some_and(|(_, _, s)| s.get_keymap().key_repeats(kc));
                    app.held = repeats.then(|| {
                        (
                            kc,
                            Instant::now() + Duration::from_millis(app.rate.1 as u64),
                        )
                    });
                    app.key(kc);
                } else if app.held.is_some_and(|h| h.0 == kc) {
                    app.held = None;
                }
            }
            Event::Leave { .. } => app.held = None,
            _ => {}
        }
    }
}

/// The virtual keyboard and its manager send no events.
struct Vk;

impl Dispatch2<ZwpVirtualKeyboardManagerV1, App> for Vk {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<ZwpVirtualKeyboardV1, App> for Vk {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            self.pos = (ev.position.0 as f32, ev.position.1 as f32);
            let row = ((self.pos.1 - TOP) / ROW).floor();
            let hit = (self.pos.1 >= TOP && (row as usize) < ROWS)
                .then(|| self.top + row as usize)
                .filter(|&i| i < self.found.len());
            match ev.kind {
                PointerEventKind::Motion { .. } => {
                    if let Some(i) = hit {
                        self.select(i as isize);
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    if let Some(i) = hit {
                        self.activate(i);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let d = vertical.discrete.signum() as isize
                        + (vertical.discrete == 0) as isize * vertical.absolute.signum() as isize;
                    self.select(self.sel as isize + d);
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
