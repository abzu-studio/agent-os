//! `seek`: the Agent OS command palette (Super+K; Super+R opens it on apps).
//!
//! One box for apps, windows, settings, keybinds, files, the clipboard, sums
//! and your AI agent. An overlay near the top of the focused screen that takes
//! the keyboard until it runs something or Esc closes it; nothing stays
//! running. The selected result shows large beside the list. Ctrl+Enter makes
//! any result the subject of a question for your agent. Single-threaded: it
//! blocks in poll(2) on the Wayland socket.
//!
//! Keybinds run by being pressed: after the palette closes, a short-lived
//! virtual keyboard sends the combo, so Hyprland runs the bind as if typed.

#[allow(dead_code)]
#[path = "../../backdrop/src/binds.rs"]
mod binds;
mod calc;
mod items;
mod paint;
use ink::theme;

use std::fs::File;
use std::io::{Read, Seek};
use std::os::fd::AsFd;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use ink::Spring;
use ink::draw::Canvas;
use items::{Detail, Item, Kind, TABS};
use paint::{FOOT, H, LIST, ROW, ROWS, TOP, Thumb, View, W};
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
usage: seek [apps | --list | --detail ID | --run ID [QUERY]
              | --pick TITLE [EMPTY] | --preview FILE.ppm | --version]

Agent OS command palette: apps, windows, settings, keybinds, files, the
clipboard, sums and your AI agent. Type to search, Enter runs, Ctrl+Enter asks
your agent about the selection, Alt+Enter its other action, Tab switches the
filter, Esc closes.
  apps            open on the Apps filter (the app launcher)
  --list          print every item as JSON lines (for the companion app)
  --detail ID     print one item's preview as JSON
  --run ID        run one item by its id from --list or --detail
  --pick TITLE    choose one of the lines on stdin (`id<TAB>title<TAB>sub<TAB>hint`,
                  read as they arrive) and print its id; EMPTY shows until one does
  --preview FILE  render the palette with sample items to a PPM image
                  (SEEK_QUERY, SEEK_SEL, SEEK_OPEN, SEEK_ASK pick the scene)
";

/// The palette's name for the screen reader.
const NAME: &str = "Seek";
/// How long the hand-off to your agent plays before the palette is gone.
const SEND: Duration = Duration::from_millis(260);

fn main() -> ExitCode {
    ink::log_panics("seek");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(None),
        Some("apps") => run(Some(Kind::App)),
        Some("--list") => {
            let mut v = items::all();
            v.extend(items::files(""));
            for f in items::History::load().files() {
                if !v.iter().any(|r| r.id == f.id) {
                    v.push(f);
                }
            }
            // The companion app asks with this row's title and id prefix.
            v.extend(items::ask(""));
            print!("{}", items::json(&v));
            Ok(())
        }
        Some("--detail") => detail(&args.next().unwrap_or_default()),
        Some("--run") => {
            let id = args.next().unwrap_or_default();
            run_id(&id, &args.next().unwrap_or_default())
        }
        Some("--pick") => {
            let title = args.next().unwrap_or_default();
            run_pick(title, args.next().unwrap_or_default())
        }
        Some("--preview") => preview(&args.next().unwrap_or_else(|| "seek.ppm".into())),
        Some("-V" | "--version") => {
            println!("seek {}", env!("CARGO_PKG_VERSION"));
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
            eprintln!("seek: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--detail ID`: one item's preview, for the companion app.
fn detail(id: &str) -> Res<()> {
    let mut v = items::all();
    if let Some(p) = id.strip_prefix("f:") {
        v.extend(items::files(p));
    }
    let it = v.into_iter().find(|i| i.id == id).ok_or("no such item")?;
    let d = items::detail(&it, &items::History::load());
    println!("{}", items::detail_json(&it, &d));
    Ok(())
}

/// `--run ID`: what the companion app sends. A keybind still needs Wayland.
fn run_id(id: &str, q: &str) -> Res<()> {
    let Some((mods, key)) = items::run(id, q)? else {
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
    /// The shown results, as copies (files, sums and "ask" are built per query).
    found: Vec<Item>,
    sel: usize,
    top: usize,
    /// How long the last search took, in ms.
    took: f32,
    /// The selection's preview (by id), and its picture once decoded.
    detail: Option<(String, Detail)>,
    thumb: Option<(std::path::PathBuf, Thumb)>,
    /// What a question is about: Ctrl+Enter on a result.
    ctx: Option<(Item, Detail)>,
    /// Your agent's name.
    agent: Option<String>,
    /// Glides: the selection, the filter marker, unfolding, the preview fading in.
    sel_at: Spring,
    tab_at: Spring,
    open: Spring,
    fade: Spring,
    tick: Instant,
    /// Handing a question to your agent: since when (the palette folds away).
    sending: Option<Instant>,

    theme: theme::Theme,
    font: FontVec,
    sc: ink::scale::Scale,
    /// Larger text (accessibility), as it was when the palette opened: the
    /// surface is this much bigger than `W` x `H`.
    text: f32,
    configured: bool,
    dirty: bool,
    exit: bool,
    pos: (f32, f32),
    /// A keybind to press once the palette is gone.
    then_press: Option<(u32, String)>,
    /// Picking (`--pick`): its title and what shows while there's nothing.
    pick: Option<(String, String)>,
    /// The screen reader's view (module a11y, screen reader on): the shown
    /// results, the selection as its focus.
    reader: Option<ink::reader::Reader>,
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
            took: 0.0,
            detail: None,
            thumb: None,
            ctx: None,
            agent: None,
            sel_at: Spring::default(),
            tab_at: Spring {
                x: tab as f32,
                v: 0.0,
            },
            open: Spring::default(),
            fade: Spring::default(),
            tick: Instant::now(),
            sending: None,
            theme: theme::Theme::load(),
            font: ink::font("").ok_or("no font found")?,
            sc: Default::default(),
            text: ink::a11y::text(),
            configured: false,
            dirty: true,
            exit: false,
            pos: (0.0, 0.0),
            then_press: None,
            pick: None,
            reader: None,
        };
        Ok((app, queue, globals))
    }

    /// Rebuild the results for the query and filter.
    fn refresh(&mut self) {
        let t0 = Instant::now();
        let (kind, q) = (TABS[self.tab].0, self.query.trim());
        if let Some((it, d)) = &self.ctx {
            // A question about something: one row, the question.
            self.found = items::ask(q).into_iter().collect();
            if let Some(a) = self.found.first_mut() {
                a.id = items::ask_about(it, d, q);
                a.sub = if q.is_empty() {
                    "Type your question".into()
                } else {
                    q.into()
                };
            }
        } else {
            let path = self.pick.is_none() && q.starts_with(['/', '~']);
            let mut pool: Vec<Item> = Vec::new();
            if !path {
                pool.extend(self.items.iter().cloned());
            }
            if self.pick.is_none() && matches!(kind, None | Some(Kind::File)) {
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
            self.found = items::search(&pool, q, kind, &self.used);
            let q = self.query.trim();
            if self.pick.is_none() && kind.is_none() && !q.is_empty() {
                // A sum leads; your agent closes the list.
                if let Some(c) = calc::eval(q) {
                    let it = items::item(
                        Kind::Calc,
                        format!("= {}", c.value),
                        c.expr,
                        String::new(),
                        format!("=:{}", c.value),
                    );
                    self.found.insert(0, it);
                }
                self.found.extend(items::ask(q));
            }
        }
        self.took = t0.elapsed().as_secs_f32() * 1000.0;
        self.sel = 0;
        self.top = 0;
        self.dirty = true;
        self.preview();
    }

    /// Point the preview at the selection (its picture follows once it rests).
    fn preview(&mut self) {
        if self.pick.is_some() {
            return;
        }
        let Some(it) = self.found.get(self.sel) else {
            self.detail = None;
            return;
        };
        if self.detail.as_ref().is_some_and(|d| d.0 == it.id) {
            return;
        }
        // A question shows what it is about.
        let d = match (&self.ctx, it.kind) {
            (Some(_), _) => Detail {
                verb: "Ask",
                ..Detail::default()
            },
            _ => items::detail(it, &self.used),
        };
        self.detail = Some((it.id.clone(), d));
        self.fade = Spring::default();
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
        self.preview();
    }

    /// Run the result at `i`: its own action, or with Alt its other one.
    fn activate(&mut self, i: usize, alt: bool) {
        let Some(it) = self.found.get(i) else { return };
        if self.pick.is_some() {
            println!("{}", it.id);
            self.exit = true;
            return;
        }
        let id = match (&self.detail, alt) {
            (Some((_, d)), true) => match &d.alt {
                Some(a) => a.1.clone(),
                None => return,
            },
            _ => it.id.clone(),
        };
        match items::run(&id, &self.query) {
            Ok(k) => self.then_press = k,
            Err(e) => eprintln!("seek: {}: {e}", it.title),
        }
        // A question plays its hand-off: the trace runs as the palette folds.
        if it.kind == Kind::Agent && !alt {
            self.sending = Some(Instant::now());
            self.dirty = true;
        } else {
            self.exit = true;
        }
    }

    /// Ctrl+Enter: make the selection the subject of a question.
    fn about(&mut self) {
        let Some(it) = self.found.get(self.sel).cloned() else {
            return;
        };
        if it.kind == Kind::Agent || self.ctx.is_some() || self.agent.is_none() {
            return self.activate(self.sel, false);
        }
        let d = items::detail(&it, &self.used);
        self.ctx = Some((it, d));
        self.query.clear();
        self.refresh();
    }

    fn key(&mut self, kc: xkb::Keycode) {
        let Some((_, _, st)) = &self.keymap else {
            return;
        };
        if self.sending.is_some() {
            return;
        }
        let sym = st.key_get_one_sym(kc);
        let on = |m| st.mod_name_is_active(m, xkb::STATE_MODS_EFFECTIVE);
        let (ctrl, alt) = (on(xkb::MOD_NAME_CTRL), on(xkb::MOD_NAME_ALT));
        let text = st.key_get_utf8(kc);
        let page = ROWS as isize - 1;
        let s = self.sel as isize;
        match sym {
            Keysym::Escape if self.ctx.is_some() => {
                self.ctx = None;
                self.query.clear();
                self.refresh();
            }
            Keysym::Escape => self.exit = true,
            Keysym::Return | Keysym::KP_Enter if ctrl && self.pick.is_none() => self.about(),
            Keysym::Return | Keysym::KP_Enter => self.activate(self.sel, alt),
            Keysym::Up | Keysym::KP_Up => self.select(s - 1),
            Keysym::Down | Keysym::KP_Down => self.select(s + 1),
            Keysym::Page_Up => self.select(s - page),
            Keysym::Page_Down => self.select(s + page),
            Keysym::Tab | Keysym::ISO_Left_Tab if self.pick.is_none() && self.ctx.is_none() => {
                let back = sym == Keysym::ISO_Left_Tab;
                self.tab = (self.tab + if back { TABS.len() - 1 } else { 1 }) % TABS.len();
                self.refresh();
            }
            Keysym::BackSpace if self.query.is_empty() && self.ctx.is_some() => {
                self.ctx = None;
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
            _ if !ctrl && !alt && !text.is_empty() && !text.chars().any(char::is_control) => {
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

    /// Glide the selection, filter marker, unfolding and preview. True while
    /// anything moves.
    fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        let (o, z) = ink::MOVE;
        let (fo, fz) = ink::FADE;
        let target = if self.sending.is_some() { 0.0 } else { 1.0 };
        let moved = [
            self.sel_at.step((self.sel - self.top) as f32, o, z, dt),
            self.tab_at.step(self.tab as f32, o, z, dt),
            self.open.step(target, o * 0.8, z, dt),
            self.fade.step(1.0, fo, fz, dt),
        ]
        .contains(&true);
        if self.sending.is_some_and(|t| t.elapsed() >= SEND) {
            self.exit = true;
        }
        self.dirty |= moved;
        moved
    }

    /// The agent row's trace beats while it is selected, and while sending.
    fn beating(&self) -> bool {
        self.sending.is_some()
            || self
                .found
                .get(self.sel)
                .is_some_and(|i| i.kind == Kind::Agent)
    }

    /// Decode the selection's picture, once it has come to rest on one.
    fn picture(&mut self) {
        let want = self.detail.as_ref().and_then(|d| d.1.image.clone());
        if want.as_ref() == self.thumb.as_ref().map(|t| &t.0) {
            return;
        }
        self.thumb = None;
        let Some(p) = want else { return };
        let k = self.sc.get();
        let (mw, mh) = (((W - LIST - 56.0) * k) as usize, (200.0 * k) as usize);
        // Huge files would stall typing: leave them to their app.
        let data = std::fs::metadata(&p)
            .ok()
            .filter(|m| m.len() < 24 << 20)
            .and_then(|_| std::fs::read(&p).ok());
        if let Some(t) = data.and_then(|d| paint::thumb(&d, mw, mh, self.theme.dark)) {
            self.thumb = Some((p, t));
            self.dirty = true;
        }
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

    /// The shown results' rows (layout units), each with its place on screen.
    fn rows(&self) -> Vec<((f32, f32, f32, f32), usize)> {
        let list = if self.detail.is_some() { LIST } else { W };
        (0..(self.found.len() - self.top.min(self.found.len())).min(ROWS))
            .map(|i| ((0.0, TOP + i as f32 * ROW, list, ROW), i))
            .collect()
    }

    fn draw(&mut self) {
        let Some(layer) = &self.layer else { return };
        if !self.configured {
            return;
        }
        let s = self.sc.get();
        let (lw, lh) = (logical(W, self.text), logical(H, self.text));
        let (w, h) = self.sc.px(lw, lh);
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("seek: could not allocate a {w}x{h} buffer");
            return;
        };
        let mut c = Canvas {
            buf,
            w: w as usize,
            h: h as usize,
        };
        let top = self.top.min(self.found.len());
        if self.reader.is_some() {
            ink::reader::record();
        }
        paint::paint(
            &mut c,
            &View {
                t: &self.theme,
                font: &self.font,
                k: s * self.text,
                query: &self.query,
                found: &self.found[top..],
                sel: self.sel - top,
                sel_at: self.sel_at.x,
                tab_at: self.tab_at.x,
                tab: self.tab,
                pick: self.pick.as_ref().map(|p| (p.0.as_str(), p.1.as_str())),
                detail: match &self.ctx {
                    Some(c) => Some(&c.1),
                    None => self.detail.as_ref().map(|d| &d.1),
                },
                thumb: self.thumb.as_ref().map(|t| &t.1),
                ctx: self.ctx.as_ref().map(|c| &c.0),
                open: self.open.x,
                fade: self.fade.x,
                count: self.found.len(),
                took: self.took,
                // Agents wear the theme's signal colour.
                agent: self.agent.as_deref().map(|a| (a, self.theme.signal)),
                beat: ink::pulse(),
                sending: self.sending.is_some(),
            },
        );
        let rows = self.rows();
        if let Some(r) = &mut self.reader {
            r.show(&rows, s * self.text, Some(self.sel - top));
        }
        self.dirty = false;
        let surface = layer.wl_surface();
        self.sc.set(surface, lw, lh);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            layer.commit();
        }
    }
}

fn run(tab: Option<Kind>) -> Res<()> {
    run_with(tab, None)
}

/// `--pick`: the palette's look and keys over items read from stdin.
fn run_pick(title: String, empty: String) -> Res<()> {
    run_with(None, Some((title, empty)))
}

/// One `id<TAB>title<TAB>sub<TAB>hint` line from `--pick`'s stdin.
fn pick_item(l: &str) -> Option<Item> {
    let mut f = l.split('\t');
    let id = f.next().filter(|s| !s.is_empty())?.to_string();
    let title = f.next().unwrap_or(&id).to_string();
    let sub = f.next().unwrap_or_default().into();
    let hint = f.next().unwrap_or_default().into();
    Some(items::item(Kind::App, title, sub, hint, id))
}

/// A layout length in logical pixels at text scale `k`.
fn logical(len: f32, k: f32) -> i32 {
    (len * k).round() as i32
}

fn run_with(tab: Option<Kind>, pick: Option<(String, String)>) -> Res<()> {
    let (mut app, mut queue, globals) = App::new(tab)?;
    app.pick = pick;
    let qh = queue.handle();
    let shell = LayerShell::bind(&globals, &qh)?;
    let layer = shell.create_layer_surface(
        &qh,
        app.compositor.create_surface(&qh),
        Layer::Overlay,
        Some("seek"),
        None,
    );
    layer.set_anchor(Anchor::TOP);
    layer.set_size(logical(W, app.text) as u32, logical(H, app.text) as u32);
    layer.set_margin(160, 0, 0, 0);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();
    app.sc = ink::scale::Scaler::bind(&globals, &qh).surface(layer.wl_surface(), &qh);
    app.layer = Some(layer);
    // Read what to search after the window is asked for, so it shows at once.
    if app.pick.is_none() {
        app.items = items::all();
        app.used = items::History::load();
        app.recent = items::files("");
        for f in app.used.files() {
            if !app.recent.iter().any(|r| r.id == f.id) {
                app.recent.push(f);
            }
        }
        app.agent = roster::active()
            .filter(|a| a.installed())
            .map(|a| a.label.clone());
    }
    app.refresh();
    app.reader = ink::reader::Reader::new(NAME);
    // Picking: items arrive on stdin while the palette is open.
    let mut stdin = app.pick.is_some().then(std::io::stdin);
    let mut part = String::new();

    let watch = ink::ThemeWatch::new()?;
    loop {
        queue.dispatch_pending(&mut app)?;
        // Esc or Enter may have come with its release in one read: act now.
        if app.exit {
            break;
        }
        let moving = app.step();
        if !moving {
            app.picture();
        }
        let beating = app.beating();
        if app.dirty || beating {
            app.draw();
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        // Wake for the next animation frame, the trace's next beat, or the
        // next key repeat.
        let mut wait = if moving {
            Some(Duration::from_millis(6))
        } else {
            beating.then_some(ink::PULSE_FRAME)
        };
        if let Some((_, at)) = app.held {
            let r = at.saturating_duration_since(Instant::now());
            wait = Some(wait.map_or(r, |w| w.min(r)));
        }
        let (wl, th, inp, rd) = {
            let fd = guard.connection_fd();
            let mut fds = vec![
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            let inp = stdin.as_ref().map(|i| {
                fds.push(PollFd::new(i, PollFlags::IN));
                fds.len() - 1
            });
            let rd = app.reader.as_ref().map(|r| {
                fds.push(PollFd::new(r.fd(), PollFlags::IN));
                fds.len() - 1
            });
            let ts = wait.map(|w| Timespec {
                tv_sec: w.as_secs() as _,
                tv_nsec: w.subsec_nanos() as _,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: Option<usize>| i.is_some_and(|i| !fds[i].revents().is_empty());
            (r(Some(0)), r(Some(1)), r(inp), r(rd))
        };
        // The screen reader moved to a result, or pressed it.
        if rd {
            let (top, rows) = (app.top, app.rows());
            for (i, press) in app
                .reader
                .as_mut()
                .map(|r| r.asks(&rows))
                .unwrap_or_default()
            {
                if press {
                    app.activate(top + i, false);
                } else {
                    app.select((top + i) as isize);
                }
            }
        }
        if inp && let Some(i) = &stdin {
            let mut b = [0; 4096];
            // Straight from the fd: std's buffer would hide lines from poll.
            let n = rustix::io::read(i.as_fd(), &mut b).unwrap_or(0);
            if n == 0 {
                stdin = None;
            }
            part.push_str(&String::from_utf8_lossy(&b[..n]));
            while let Some(e) = part.find('\n') {
                let l: String = part.drain(..=e).collect();
                app.items.extend(pick_item(l.trim_end_matches('\n')));
            }
            let sel = app.found.get(app.sel).map(|i| i.id.clone());
            app.refresh();
            // New rows don't steal the selection.
            if let Some(at) = sel.and_then(|id| app.found.iter().position(|i| i.id == id)) {
                app.select(at as isize);
            }
        }
        if th && watch.fired() {
            app.theme = theme::Theme::load();
            ink::reader::sync(&mut app.reader, NAME);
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

/// Render the palette with sample results to a PPM file, for checking the look
/// (and the README's pictures). The scene comes from the environment:
/// SEEK_QUERY (default "te"), SEEK_SEL (row, may be fractional mid-glide),
/// SEEK_OPEN and SEEK_FADE (0..1), SEEK_ASK=1 (asking about a
/// file), SEEK_SEND=1 (handing it over), SEEK_BEAT (the trace's phase), SEEK_PICK=1 (the `--pick` chooser).
fn preview(out: &str) -> Res<()> {
    let env = |k: &str| std::env::var(k).ok();
    let num = |k: &str, d: f32| env(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let it = |kind, t: &str, s: &str, h: &str, id: &str| {
        items::item(kind, t.into(), s.into(), h.into(), id.into())
    };
    let pick = env("SEEK_PICK").is_some();
    // The agent the registry would pick here, named as the real palette names it.
    let ag = roster::active().map_or("Agent", |a| a.label.as_str());
    let ask_row = |sub: &str| it(Kind::Agent, &format!("Ask {ag}"), sub, ag, "c:");
    let sample = if pick {
        vec![
            it(Kind::App, "Studio iPhone", "", "AirDrop", "1"),
            it(Kind::App, "Studio MacBook Air", "", "AirDrop", "2"),
            it(Kind::App, "Living Room iPad", "", "AirDrop", "3"),
        ]
    } else {
        vec![
            it(Kind::App, "Terminal", "Use the command line", "", "a:kitty"),
            it(
                Kind::Window,
                "README.md — atlas",
                "kitty · workspace 2",
                "",
                "w:1",
            ),
            it(
                Kind::Setting,
                "Theme: tokyo night",
                "Theme",
                "",
                "theme tokyo-night",
            ),
            it(
                Kind::Key,
                "Open terminal",
                "",
                "Super + Return",
                "k:64:Return",
            ),
            it(
                Kind::App,
                "Task Manager",
                "CPU, memory, GPU and processes",
                "",
                "a:gauge",
            ),
            it(
                Kind::File,
                "roadmap-notes.md",
                "~/Documents/atlas",
                "",
                "f:1",
            ),
            it(
                Kind::Clip,
                "cargo build --release -p atlas-server",
                "2 min ago · 38 B",
                "",
                "p:1",
            ),
            it(
                Kind::Setting,
                "Module: gaming",
                "Low-latency game rules",
                "ON",
                "m:gaming",
            ),
            it(Kind::Setting, "Text size", "Display", "", "a:2"),
        ]
    };
    let q = env("SEEK_QUERY").unwrap_or_else(|| if pick { String::new() } else { "te".into() });
    let ask = env("SEEK_ASK").is_some();
    let mut found = items::search(&sample, &q, None, &items::History::default());
    if !pick && !q.is_empty() && !ask {
        if let Some(c) = calc::eval(&q) {
            found.insert(
                0,
                it(Kind::Calc, &format!("= {}", c.value), &c.expr, "", "=:"),
            );
        }
        found.push(ask_row(&q));
    }
    let sel = num("SEEK_SEL", 0.0);
    let si = (sel.round() as usize).min(found.len().saturating_sub(1));
    // Sample previews, as the real ones would read on a demo machine.
    let detail = |i: &Item| -> Detail {
        let mut d = Detail {
            verb: "Open",
            ..Detail::default()
        };
        let f = |a: &[(&'static str, &str)]| a.iter().map(|x| (x.0, x.1.to_string())).collect();
        match i.kind {
            Kind::App => {
                d.verb = "Launch";
                d.body = vec![i.sub.clone()];
                d.facts = f(&[
                    ("Command", &i.id[2..]),
                    ("Runs", "214"),
                    ("Last", "3 min ago"),
                ]);
            }
            Kind::Window => {
                d.verb = "Focus";
                d.alt = Some(("Close", String::new()));
                d.map = vec![
                    ([0.0, 0.0, 0.5, 1.0], true),
                    ([0.5, 0.0, 0.5, 0.5], false),
                    ([0.5, 0.5, 0.5, 0.5], false),
                ];
                d.facts = f(&[
                    ("App", "kitty"),
                    ("Workspace", "2"),
                    ("Size", "1712 × 1392"),
                    ("Memory", "96.4 MB"),
                ]);
            }
            Kind::Setting if i.hint == "ON" => {
                d.verb = "Dial";
                d.facts = f(&[("Module", "gaming"), ("State", "ON")]);
                d.body = vec![i.sub.clone()];
            }
            Kind::Setting => {
                d.verb = "Apply";
                d.swatch = vec![
                    0x1a1b26, 0x24283b, 0x565f89, 0xa9b1d6, 0xc0caf5, 0x3d59a1, 0x7aa2f7, 0x7dcfff,
                    0x9ece6a, 0xe0af68, 0xf7768e, 0xbb9af7,
                ];
                d.body = vec!["Night blues with neon accents.".into()];
                d.facts = f(&[("Runs", "6"), ("Last", "2 d ago")]);
            }
            Kind::Key => {
                d.verb = "Press";
                d.keys = i.hint.split(" + ").map(str::to_owned).collect();
            }
            Kind::File => {
                d.alt = Some(("Folder", String::new()));
                d.facts = f(&[("Size", "2.4 KB"), ("Modified", "18 min ago")]);
                d.body = [
                    "# Atlas: roadmap notes",
                    "",
                    "## This week",
                    "- ship the sync engine behind a flag",
                    "- profile cold start (target < 120 ms)",
                    "- review the onboarding copy with design",
                    "",
                    "## Next",
                    "- offline mode: conflict resolution",
                    "- metrics dashboard for the beta cohort",
                ]
                .map(String::from)
                .to_vec();
            }
            Kind::Clip => {
                d.verb = "Copy";
                d.alt = Some(("Forget", String::new()));
                d.facts = f(&[("Copied", "2 min ago · 38 B")]);
                d.body = vec![i.title.clone()];
            }
            Kind::Calc => {
                d.verb = "Copy";
                if let Some(c) = calc::eval(&q) {
                    d.big = c.value;
                    d.facts = c.table.into_iter().map(|(x, u)| (u, x)).collect();
                }
            }
            Kind::Agent => {
                d.verb = "Ask";
                d.body = vec![if ask {
                    "Summarise this week's notes into three bullets".into()
                } else {
                    q.clone()
                }];
            }
        }
        d
    };
    // Asking: about the sample file.
    let ctx = ask
        .then(|| sample.iter().find(|i| i.kind == Kind::File).cloned())
        .flatten();
    let ctx_detail = ctx.as_ref().map(&detail);
    if ctx.is_some() {
        let sub = if q.is_empty() {
            "Type your question"
        } else {
            &q
        };
        found = vec![ask_row(sub)];
    }
    let sel_detail = found.get(if ask { 0 } else { si }).map(&detail);
    let (t, font, k) = (theme::Theme::load(), ink::font("").ok_or("no font")?, 2.0);
    let (w, h) = ((W * k) as usize, (H * k) as usize);
    let mut buf = vec![0u8; w * h * 4];
    paint::paint(
        &mut Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &View {
            t: &t,
            font: &font,
            k,
            query: &q,
            found: &found,
            sel: if ask { 0 } else { si },
            sel_at: if ask { 0.0 } else { sel },
            tab_at: 0.0,
            tab: 0,
            pick: pick.then_some(("AirDrop photo.jpg", "")),
            detail: if pick {
                None
            } else {
                ctx_detail.as_ref().or(sel_detail.as_ref())
            },
            thumb: None,
            ctx: ctx.as_ref(),
            open: num("SEEK_OPEN", 1.0),
            fade: num("SEEK_FADE", 1.0),
            count: found.len(),
            took: if pick { 0.0 } else { 0.4 },
            agent: (!pick).then_some((ag, t.signal)),
            beat: num("SEEK_BEAT", 0.3),
            sending: env("SEEK_SEND").is_some(),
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
            Event::Enter { .. } | Event::Leave { .. } => {
                let on = matches!(ev, Event::Enter { .. });
                if !on {
                    app.held = None;
                }
                if let Some(r) = &mut app.reader {
                    r.focus(on);
                }
            }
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
            self.pos = (
                ev.position.0 as f32 / self.text,
                ev.position.1 as f32 / self.text,
            );
            let row = ((self.pos.1 - TOP) / ROW).floor();
            let list = if self.detail.is_some() { LIST } else { W };
            let hit = (self.pos.1 >= TOP && self.pos.1 < H - FOOT && self.pos.0 < list)
                .then(|| self.top + row as usize)
                .filter(|&i| i < self.found.len() && row >= 0.0 && (row as usize) < ROWS);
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
                        self.activate(i, false);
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
