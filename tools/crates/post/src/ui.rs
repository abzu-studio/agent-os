//! The window: a client of the engine. It watches the engine's state, asks
//! for a thread's text when it's shown, and sends what the user does. Typing
//! uses the compositor's keymap (xkbcommon), so every layout works.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use ab_glyph::FontVec;
use ink::{draw, theme};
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
use xkbcommon::xkb::{self, Keysym};

use crate::net::Res;
use crate::paint::{self, Hit, It, Mode, Rect, View};
use crate::serve;

/// How long Send must be held.
const HOLD: Duration = Duration::from_millis(700);

#[derive(Default)]
struct Model {
    items: Vec<It>,
    accounts: usize,
    agent: String,
    busy: String,
    err: String,
    offset: i64,
    rows: Vec<usize>,
    focus: usize,
    filed: Vec<(String, usize)>,
    later: usize,
    sel: usize,
    bodies: HashMap<String, String>,
    scroll: usize,
    /// The draft being edited: (id, text, cursor).
    edit: Option<(String, String, usize)>,
    fields: [String; 3],
    field: usize,
    cursor: usize,
    /// Searching: what's typed after `/`.
    query: Option<String>,
    /// All mail rather than the brief.
    all: bool,
    undo: bool,
    unsorted: usize,
}

impl Model {
    fn state(&mut self, v: &serde_json::Value) {
        let keep = self.rows.get(self.sel).map(|&i| self.items[i].id.clone());
        self.items = serde_json::from_value(v["items"].clone()).unwrap_or_default();
        self.accounts = v["accounts"].as_array().map_or(0, Vec::len);
        let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        (self.agent, self.busy, self.err) = (s("agent"), s("busy"), s("err"));
        self.offset = v["offset"].as_i64().unwrap_or(0);
        self.undo = v["undo"].as_bool().unwrap_or(false);
        self.layout(keep);
    }

    /// Rows from the items: the brief, or what a search finds.
    fn layout(&mut self, keep: Option<String>) {
        self.unsorted = self.items.iter().filter(|i| i.lane == "new").count();
        if self.all {
            // Everything kept, newest first (the engine sends them so), or what a search finds.
            let q = self.query.as_deref().unwrap_or("").to_lowercase();
            let hit = |i: &It| {
                q.is_empty()
                    || [&i.name, &i.addr, &i.subject, &i.brief]
                        .iter()
                        .any(|f| f.to_lowercase().contains(&q))
            };
            self.rows = (0..self.items.len())
                .filter(|&i| hit(&self.items[i]))
                .collect();
            self.focus = self.rows.len();
            if let Some(id) = keep
                && let Some(r) = self.rows.iter().position(|&i| self.items[i].id == id)
            {
                self.sel = r;
            }
            self.sel = self.sel.min(self.rows.len().saturating_sub(1));
            return;
        }
        // Due first, then newest; mail the agent hasn't read yet waits last.
        let mut focus: Vec<usize> = (0..self.items.len())
            .filter(|&i| matches!(self.items[i].lane.as_str(), "focus" | "new"))
            .collect();
        focus.sort_by_key(|&i| (self.items[i].due.is_empty(), self.items[i].lane == "new"));
        let fyi = (0..self.items.len()).filter(|&i| self.items[i].lane == "fyi");
        self.focus = focus.len();
        self.rows = focus.into_iter().chain(fyi).collect();
        self.later = self.items.iter().filter(|i| i.lane == "later").count();
        let mut filed: Vec<(String, usize)> = Vec::new();
        for i in self.items.iter().filter(|i| i.lane == "filed") {
            let k = if i.kind.is_empty() { "other" } else { &i.kind };
            match filed.iter_mut().find(|f| f.0 == k) {
                Some(f) => f.1 += 1,
                None => filed.push((k.to_owned(), 1)),
            }
        }
        filed.sort_by_key(|f| std::cmp::Reverse(f.1));
        self.filed = filed;
        if let Some(id) = keep
            && let Some(r) = self.rows.iter().position(|&i| self.items[i].id == id)
        {
            self.sel = r;
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    fn cur(&self) -> Option<&It> {
        self.rows.get(self.sel).map(|&i| &self.items[i])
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
    size: (i32, i32),
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keymap: Option<xkb::State>,
    rate: (u32, u32),
    held: Option<(xkb::Keycode, Instant)>,

    eng: UnixStream,
    inbuf: Vec<u8>,
    m: Model,
    mode: Mode,
    hold: Option<Instant>,
    theme: theme::Theme,
    font: FontVec,
    sc: ink::scale::Scale,
    configured: bool,
    dirty: bool,
    exit: bool,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    pos: (f32, f32),
    /// The keys overlay (`?`).
    help: bool,
}

/// The engine's socket; systemd starts it, else start it here.
fn engine() -> Res<UnixStream> {
    if let Ok(s) = UnixStream::connect(serve::sock()) {
        return Ok(s);
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(me)
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(serve::sock()) {
            return Ok(s);
        }
    }
    Err("the mail engine didn't start".into())
}

pub fn run() -> Res<()> {
    let mut eng = engine()?;
    eng.write_all(b"watch\n").map_err(|e| e.to_string())?;
    eng.set_nonblocking(true).map_err(|e| e.to_string())?;
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| e.to_string())?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| e.to_string())?;
    let window = XdgShell::bind(&globals, &qh)
        .map_err(|e| e.to_string())?
        .create_window(compositor.create_surface(&qh), WindowDecorations::None, &qh);
    let sc = ink::scale::Scaler::bind(&globals, &qh).surface(window.wl_surface(), &qh);
    window.set_app_id("post");
    window.set_title("Post");
    window.set_min_size(Some((720, 520)));
    window.commit();
    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: Default::default(),
        compositor,
        shm,
        window,
        size: (1280, 820),
        pointer: None,
        keyboard: None,
        keymap: None,
        rate: (25, 600),
        held: None,
        eng,
        inbuf: Vec::new(),
        m: Model::default(),
        mode: Mode::Brief,
        hold: None,
        theme: theme::Theme::load(),
        font: ink::font("").ok_or("no font found")?,
        sc,
        configured: false,
        dirty: true,
        exit: false,
        hits: Vec::new(),
        hover: None,
        pos: (0.0, 0.0),
        help: false,
    };
    let watch = ink::ThemeWatch::new().map_err(|e| e.to_string())?;
    let born = Instant::now();
    while !app.exit {
        queue
            .dispatch_pending(&mut app)
            .map_err(|e| e.to_string())?;
        if let Some(h) = app.hold
            && h.elapsed() >= HOLD
        {
            app.hold = None;
            app.send();
        }
        let moving = app.hold.is_some() || !app.m.busy.is_empty() && !ink::a11y::still();
        if app.dirty || moving {
            app.draw(born);
        }
        app.pool.trim();
        queue.flush().map_err(|e| e.to_string())?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let mut wait = if app.hold.is_some() {
            Some(Duration::from_millis(16))
        } else {
            moving.then_some(ink::PULSE_FRAME)
        };
        if let Some((_, at)) = app.held {
            let r = at.saturating_duration_since(Instant::now());
            wait = Some(wait.map_or(r, |w| w.min(r)));
        }
        let (wl, eng, th) = {
            let fd = guard.connection_fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&app.eng, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            let ts = app.pool.wait(wait).or(wait.map(|w| Timespec {
                tv_sec: w.as_secs() as _,
                tv_nsec: w.subsec_nanos() as _,
            }));
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.to_string()),
            }
            let r = |i: usize| !fds[i].revents().is_empty();
            (r(0), r(1), r(2))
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
                    return Err(e.to_string());
                }
            }
        } else {
            drop(guard);
        }
        if eng {
            app.engine()?;
        }
        if let Some((kc, at)) = app.held
            && at <= Instant::now()
        {
            app.held = Some((
                kc,
                at + Duration::from_millis(1000 / app.rate.0.max(1) as u64),
            ));
            app.key(kc, true);
        }
    }
    // Leave nothing half-typed behind.
    app.save_edit();
    Ok(())
}

impl App {
    fn tell(&mut self, l: &str) {
        let _ = self.eng.write_all(format!("{l}\n").as_bytes());
    }

    fn engine(&mut self) -> Res<()> {
        let mut b = [0; 65536];
        loop {
            match self.eng.read(&mut b) {
                Ok(0) => {
                    // The engine restarted (accounts changed, an update): watch the new one.
                    std::thread::sleep(Duration::from_millis(300));
                    self.eng = engine()?;
                    self.eng.write_all(b"watch\n").map_err(|e| e.to_string())?;
                    self.eng.set_nonblocking(true).map_err(|e| e.to_string())?;
                    self.m.bodies.clear();
                    return Ok(());
                }
                Ok(n) => self.inbuf.extend_from_slice(&b[..n]),
                Err(_) => break,
            }
        }
        while let Some(i) = self.inbuf.iter().position(|&c| c == b'\n') {
            let l: Vec<u8> = self.inbuf.drain(..=i).collect();
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&l) else {
                continue;
            };
            if v["state"].is_object() {
                self.m.state(&v["state"]);
            } else if v["list"] == "body" {
                let (id, t) = (
                    v["id"].as_str().unwrap_or(""),
                    v["text"].as_str().unwrap_or(""),
                );
                self.m.bodies.insert(id.to_owned(), t.to_owned());
            }
            self.dirty = true;
        }
        self.want_body();
        Ok(())
    }

    /// Ask for the shown thread's text once.
    fn want_body(&mut self) {
        if let Some(id) = self.m.cur().map(|i| i.id.clone())
            && !self.m.bodies.contains_key(&id)
        {
            self.m.bodies.insert(id.clone(), String::new());
            self.tell(&format!("read {id}"));
        }
    }

    fn select(&mut self, r: isize) {
        let n = self.m.rows.len() as isize;
        if n == 0 {
            return;
        }
        // The queue walks one lane: focus, or worth knowing.
        let (lo, hi) = match self.mode {
            Mode::Queue if self.m.sel < self.m.focus => (0, self.m.focus as isize - 1),
            Mode::Queue => (self.m.focus as isize, n - 1),
            _ => (0, n - 1),
        };
        self.save_edit();
        self.m.sel = r.clamp(lo, hi.max(lo)) as usize;
        self.m.scroll = 0;
        self.want_body();
        self.dirty = true;
    }

    fn save_edit(&mut self) {
        if let Some((id, t, _)) = self.m.edit.take() {
            if self.m.items.iter().any(|i| i.id == id && i.draft != t) {
                if let Some(i) = self.m.items.iter_mut().find(|i| i.id == id) {
                    i.draft.clone_from(&t);
                }
                let j = serde_json::Value::String(t).to_string();
                self.tell(&format!("draft {id} {j}"));
            }
            self.dirty = true;
        }
    }

    fn act(&mut self, verb: &str) {
        let Some(id) = self.m.cur().map(|i| i.id.clone()) else {
            return;
        };
        self.save_edit();
        self.tell(&format!("{verb} {id}"));
        // Show the next one straight away; the engine confirms.
        if matches!(verb, "done" | "delete" | "later" | "focus") {
            let r = self.m.rows.remove(self.m.sel);
            if self.m.sel < self.m.focus || r == usize::MAX {
                self.m.focus = self.m.focus.saturating_sub(1);
            }
            if verb == "later" {
                self.m.later += 1;
            }
            self.m.sel = self.m.sel.min(self.m.rows.len().saturating_sub(1));
            self.m.scroll = 0;
            self.want_body();
        }
        self.dirty = true;
    }

    /// Send what's held: the reply, or the new message.
    fn send(&mut self) {
        match self.mode {
            Mode::Compose => {
                let [to, subject, body] = std::mem::take(&mut self.m.fields);
                if to.trim().is_empty() || body.trim().is_empty() {
                    self.m.err = "a message needs an address and some text".into();
                    self.m.fields = [to, subject, body];
                    return;
                }
                let j = serde_json::json!({"to": to, "subject": subject, "body": body});
                self.tell(&format!("new {j}"));
                (self.mode, self.m.cursor, self.m.field) = (Mode::Brief, 0, 0);
            }
            Mode::Queue | Mode::Brief | Mode::All => {
                let empty = self.m.edit.as_ref().map_or_else(
                    || self.m.cur().is_none_or(|i| i.draft.trim().is_empty()),
                    |e| e.1.trim().is_empty(),
                );
                if empty {
                    self.m.err = "nothing to send: write a reply first (r)".into();
                    return;
                }
                self.act("send");
            }
        }
        self.dirty = true;
    }

    fn start_hold(&mut self) {
        let can = match self.mode {
            Mode::Compose => true,
            _ => self
                .m
                .cur()
                .is_some_and(|i| matches!(i.lane.as_str(), "focus" | "later" | "new")),
        };
        if can && self.hold.is_none() {
            self.hold = Some(Instant::now());
        }
    }

    fn stop_hold(&mut self) {
        if self.hold.take().is_some() {
            self.dirty = true;
        }
    }

    fn open(&mut self) {
        match self.mode {
            Mode::Brief | Mode::All if !self.m.rows.is_empty() => {
                self.mode = Mode::Queue;
                self.want_body();
            }
            Mode::Queue => self.edit(),
            _ => {}
        }
        self.dirty = true;
    }

    fn edit(&mut self) {
        if self.m.edit.is_none()
            && let Some(i) = self
                .m
                .cur()
                .filter(|i| matches!(i.lane.as_str(), "focus" | "later" | "new"))
        {
            self.m.edit = Some((i.id.clone(), i.draft.clone(), i.draft.len()));
            self.mode = Mode::Queue;
        }
        self.dirty = true;
    }

    fn back(&mut self) {
        match self.mode {
            _ if self.m.edit.is_some() => self.save_edit(),
            Mode::Queue | Mode::Compose if self.m.all => self.mode = Mode::All,
            Mode::Queue | Mode::Compose => self.mode = Mode::Brief,
            Mode::All if self.m.query.is_some() => {
                self.m.query = None;
                self.m.layout(None);
            }
            Mode::All => self.show(false),
            Mode::Brief => self.exit = true,
        }
        self.dirty = true;
    }

    fn tone(&mut self) {
        let Some(i) = self.m.cur() else {
            return;
        };
        let next = match i.tone.as_str() {
            "" | "brief" => "warm",
            "warm" => "formal",
            _ => "brief",
        };
        let id = i.id.clone();
        self.m.edit = None;
        self.tell(&format!("redraft {id} {next}"));
        if let Some(x) = self.m.items.iter_mut().find(|x| x.id == id) {
            x.tone = next.into();
        }
        self.dirty = true;
    }

    fn add(&mut self) {
        let t = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
        let me = std::env::current_exe().unwrap_or_else(|_| "post".into());
        let _ = std::process::Command::new(t)
            .arg("-e")
            .arg(me)
            .arg("add")
            .env("POST_PAUSE", "1")
            .spawn();
    }

    /// The text under the cursor: (text, cursor), the draft or a field.
    fn text(&mut self) -> Option<(&mut String, &mut usize)> {
        if let Some((_, t, c)) = &mut self.m.edit {
            return Some((t, c));
        }
        (self.mode == Mode::Compose).then(|| (&mut self.m.fields[self.m.field], &mut self.m.cursor))
    }

    fn typing(&self) -> bool {
        self.m.edit.is_some() || self.mode == Mode::Compose
    }

    fn key(&mut self, kc: xkb::Keycode, repeat: bool) {
        let Some(st) = &self.keymap else {
            return;
        };
        let sym = st.key_get_one_sym(kc);
        let on = |m| st.mod_name_is_active(m, xkb::STATE_MODS_EFFECTIVE);
        let (ctrl, shift) = (on(xkb::MOD_NAME_CTRL), on(xkb::MOD_NAME_SHIFT));
        let utf = st.key_get_utf8(kc);
        self.dirty = true;
        if matches!(sym, Keysym::Return | Keysym::KP_Enter) && (shift || ctrl) {
            if !repeat {
                self.start_hold();
            }
            return;
        }
        if sym == Keysym::Escape {
            return self.back();
        }
        if self.help {
            self.help = false;
            return;
        }
        if self.m.query.is_some() && self.mode == Mode::All && self.m.edit.is_none() {
            return self.search_key(sym, &utf);
        }
        if self.typing() {
            return self.type_key(sym, ctrl, &utf);
        }
        let s = self.m.sel as isize;
        match sym {
            Keysym::Up | Keysym::k => self.select(s - 1),
            Keysym::Down | Keysym::j => self.select(s + 1),
            Keysym::Left if self.mode == Mode::Queue => self.select(s - 1),
            Keysym::Right if self.mode == Mode::Queue => self.select(s + 1),
            Keysym::Page_Down | Keysym::space => self.m.scroll += 10,
            Keysym::Page_Up => self.m.scroll = self.m.scroll.saturating_sub(10),
            Keysym::Return | Keysym::KP_Enter => self.open(),
            Keysym::e => self.act("done"),
            Keysym::numbersign | Keysym::Delete => self.act("delete"),
            Keysym::z => self.tell("undo"),
            Keysym::u => self.unread(),
            Keysym::b if !self.m.agent.is_empty() => self.tell("brief"),
            Keysym::d if !self.m.agent.is_empty() => self.draft(),
            Keysym::v => self.on_cur("open"),
            Keysym::p => self.on_cur("files"),
            Keysym::slash => {
                self.m.query = Some(String::new());
                self.show(true);
            }
            Keysym::Tab if matches!(self.mode, Mode::Brief | Mode::All) && self.m.accounts > 0 => {
                self.show(self.mode == Mode::Brief);
            }
            Keysym::question => self.help = true,
            Keysym::l => self.act("later"),
            Keysym::i => self.act("focus"),
            Keysym::r => self.edit(),
            Keysym::t if self.mode == Mode::Queue => self.tone(),
            Keysym::f if self.mode == Mode::Brief => self.tell("fileall"),
            Keysym::s => self.tell("sync"),
            Keysym::a if self.m.accounts == 0 => self.add(),
            Keysym::n if self.m.accounts > 0 => {
                self.save_edit();
                self.mode = Mode::Compose;
                self.m.cursor = self.m.fields[self.m.field].len();
            }
            Keysym::q => self.exit = true,
            _ => {}
        }
    }

    /// Typing a search: Enter keeps it and goes to the results, Esc clears it.
    fn search_key(&mut self, sym: Keysym, utf: &str) {
        let Some(q) = self.m.query.as_mut() else {
            return;
        };
        match sym {
            Keysym::BackSpace => {
                q.pop();
            }
            Keysym::Up | Keysym::Down => {
                let s = self.m.sel as isize + if sym == Keysym::Up { -1 } else { 1 };
                return self.select(s);
            }
            Keysym::Return | Keysym::KP_Enter => return self.open(),
            _ if !utf.is_empty() && !utf.chars().any(char::is_control) => q.push_str(utf),
            _ => return,
        }
        self.m.sel = 0;
        self.m.layout(None);
        self.want_body();
    }

    /// The brief, or all mail.
    fn show(&mut self, all: bool) {
        self.save_edit();
        if !all {
            self.m.query = None;
        }
        self.m.all = all;
        self.mode = if all { Mode::All } else { Mode::Brief };
        self.m.sel = 0;
        self.m.layout(None);
        self.want_body();
        self.dirty = true;
    }

    fn on_cur(&mut self, verb: &str) {
        if let Some(id) = self.m.cur().map(|i| i.id.clone()) {
            self.tell(&format!("{verb} {id}"));
        }
    }

    fn unread(&mut self) {
        let Some(i) = self.m.rows.get(self.m.sel).copied() else {
            return;
        };
        let it = &mut self.m.items[i];
        it.seen = !it.seen;
        let l = format!("seen {} {}", it.id, u8::from(it.seen));
        self.tell(&l);
    }

    /// Ask the agent for a reply to this thread, in its tone.
    fn draft(&mut self) {
        let Some(i) = self.m.cur() else {
            return;
        };
        let tone = if i.tone.is_empty() { "brief" } else { &i.tone };
        let l = format!("redraft {} {tone}", i.id);
        self.m.edit = None;
        self.tell(&l);
    }

    fn type_key(&mut self, sym: Keysym, ctrl: bool, utf: &str) {
        let compose = self.mode == Mode::Compose && self.m.edit.is_none();
        if compose && matches!(sym, Keysym::Tab | Keysym::ISO_Left_Tab) {
            let d = if sym == Keysym::Tab { 1 } else { 2 };
            self.m.field = (self.m.field + d) % 3;
            self.m.cursor = self.m.fields[self.m.field].len();
            return;
        }
        let single = compose && self.m.field < 2;
        let Some((t, c)) = self.text() else {
            return;
        };
        let prev = |t: &str, c: usize| t[..c].char_indices().next_back().map_or(0, |x| x.0);
        let next = |t: &str, c: usize| t[c..].chars().next().map_or(c, |ch| c + ch.len_utf8());
        let line_start = |t: &str, c: usize| t[..c].rfind('\n').map_or(0, |i| i + 1);
        let line_end = |t: &str, c: usize| t[c..].find('\n').map_or(t.len(), |i| c + i);
        match sym {
            Keysym::BackSpace if ctrl => {
                let s = t[..*c].trim_end().rfind([' ', '\n']).map_or(0, |i| i + 1);
                t.replace_range(s..*c, "");
                *c = s;
            }
            Keysym::BackSpace if *c > 0 => {
                let p = prev(t, *c);
                t.replace_range(p..*c, "");
                *c = p;
            }
            Keysym::Delete if *c < t.len() => {
                let n = next(t, *c);
                t.replace_range(*c..n, "");
            }
            Keysym::Left => *c = prev(t, *c),
            Keysym::Right => *c = next(t, *c),
            Keysym::Home => *c = line_start(t, *c),
            Keysym::End => *c = line_end(t, *c),
            Keysym::Up | Keysym::Down => {
                let (s, col) = (line_start(t, *c), t[line_start(t, *c)..*c].chars().count());
                let target = if sym == Keysym::Up {
                    (s > 0).then(|| line_start(t, s - 1))
                } else {
                    let e = line_end(t, *c);
                    (e < t.len()).then_some(e + 1)
                };
                if let Some(ts) = target {
                    let te = line_end(t, ts);
                    *c = t[ts..te].char_indices().nth(col).map_or(te, |x| ts + x.0);
                }
            }
            Keysym::Return | Keysym::KP_Enter if !single => {
                t.insert(*c, '\n');
                *c += 1;
            }
            Keysym::a if ctrl => *c = 0,
            Keysym::e if ctrl => *c = t.len(),
            _ if !ctrl && !utf.is_empty() && !utf.chars().any(char::is_control) => {
                t.insert_str(*c, utf);
                *c += utf.len();
            }
            _ => {}
        }
    }

    fn press(&mut self) {
        if self.help {
            self.help = false;
            self.dirty = true;
            return;
        }
        let Some(h) = self
            .hits
            .iter()
            .rev()
            .find(|x| inside(x.0, self.pos))
            .map(|x| x.1)
        else {
            return;
        };
        self.dirty = true;
        match h {
            Hit::Row(r) => {
                if r == self.m.sel {
                    self.open();
                } else {
                    self.select(r as isize);
                }
            }
            Hit::Done => self.act("done"),
            Hit::Later => self.act("later"),
            Hit::Focus => self.act("focus"),
            Hit::Edit if self.mode == Mode::Brief => self.open(),
            Hit::Edit => self.edit(),
            Hit::Tone => self.tone(),
            Hit::Send => self.start_hold(),
            Hit::Back => self.back(),
            Hit::Sync => self.tell("sync"),
            Hit::New => {
                self.mode = Mode::Compose;
                self.m.cursor = self.m.fields[self.m.field].len();
            }
            Hit::FileAll => self.tell("fileall"),
            Hit::Brief => self.tell("brief"),
            Hit::Undo => self.tell("undo"),
            Hit::Draft => self.draft(),
            Hit::View(m) => self.show(m == Mode::All),
            Hit::Keys => self.help = true,
            Hit::Add => self.add(),
            Hit::Field(n) => {
                self.m.field = n;
                self.m.cursor = self.m.fields[n].len();
            }
        }
    }

    fn view(&self, born: Instant, u: f32, w: f32, h: f32) -> View<'_> {
        let id = self.m.cur().map(|i| i.id.as_str()).unwrap_or("");
        View {
            t: &self.theme,
            font: &self.font,
            u,
            w,
            h,
            mode: self.mode,
            accounts: self.m.accounts,
            agent: &self.m.agent,
            busy: &self.m.busy,
            err: &self.m.err,
            offset: self.m.offset,
            now: serve::now(),
            rows: &self.m.rows,
            focus: self.m.focus,
            items: &self.m.items,
            filed: &self.m.filed,
            later: self.m.later,
            sel: self.m.sel,
            body: self
                .m
                .bodies
                .get(id)
                .map(String::as_str)
                .filter(|b| !b.is_empty()),
            scroll: self.m.scroll,
            edit: self
                .m
                .edit
                .as_ref()
                .filter(|e| e.0 == id)
                .map(|e| (e.1.as_str(), e.2)),
            fields: &self.m.fields,
            field: self.m.field,
            cursor: self.m.cursor,
            hold: self.hold.map_or(0.0, |h| {
                (h.elapsed().as_secs_f32() / HOLD.as_secs_f32()).min(1.0)
            }),
            hover: self.hover,
            help: self.help,
            query: self.m.query.as_deref(),
            undo: self.m.undo,
            unsorted: self.m.unsorted,
            phase: born.elapsed().as_secs_f32() * 0.6,
        }
    }

    fn draw(&mut self, born: Instant) {
        if !self.configured {
            return;
        }
        let s = self.sc.get();
        let k = ink::a11y::text();
        let (w, h) = self.sc.px(self.size.0, self.size.1);
        // The pool lends the buffer while the view borrows the rest.
        let mut pool = std::mem::take(&mut self.pool);
        let Ok((buffer, buf)) = pool.buffer(&self.shm, w, h, wl_shm::Format::Argb8888) else {
            self.pool = pool;
            return;
        };
        let u = s * k;
        let v = self.view(born, u, self.size.0 as f32 / k, self.size.1 as f32 / k);
        let hits = paint::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        // Hits are logical; the pointer is in surface pixels.
        self.hits = hits
            .into_iter()
            .map(|(r, x)| ((r.0 * k, r.1 * k, r.2 * k, r.3 * k), x))
            .collect();
        self.dirty = false;
        let surface = self.window.wl_surface();
        self.sc.set(surface, self.size.0, self.size.1);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
        pool.shown(buffer);
        self.pool = pool;
    }
}

fn inside(r: Rect, (x, y): (f32, f32)) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

/// Render the window with sample mail to a PPM file, for checking the look.
pub fn preview(out: &str) -> Res<()> {
    let mode = match std::env::var("POST_MODE").as_deref() {
        Ok("queue") => Mode::Queue,
        Ok("compose") => Mode::Compose,
        Ok("all") => Mode::All,
        _ => Mode::Brief,
    };
    let now = serve::now();
    let it = |lane: &str,
              kind: &str,
              name: &str,
              subject: &str,
              brief: &str,
              due: &str,
              draft: &str,
              ago: i64| It {
        id: format!("x/{ago}"),
        lane: lane.into(),
        kind: kind.into(),
        name: name.into(),
        addr: format!(
            "{}@northwind.example",
            name.split(' ').next().unwrap_or("").to_lowercase()
        ),
        subject: subject.into(),
        date: now - ago,
        brief: brief.into(),
        due: due.into(),
        draft: draft.into(),
        ..Default::default()
    };
    let mut m = Model::default();
    let items = vec![
        it(
            "focus",
            "",
            "Maya Okafor",
            "Contract renewal: need your sign-off by Friday",
            "Approve the 36-month term at today's price; she also asks the start date.",
            "fri",
            "Hi Maya,\n\nApproved: 36 months at the current tier, rolling from the current end date so there's no gap. Send it over and I'll countersign today.\n\nThanks!",
            1900,
        ),
        it(
            "focus",
            "",
            "Leo Brandt",
            "Design review",
            "Pick a review slot: Tue 14:00 or Wed 10:00.",
            "today",
            "Hi Leo, [Tue 14:00 or Wed 10:00] works for me. See you then.",
            4000,
        ),
        it(
            "focus",
            "",
            "Priya Raman",
            "Launch prep",
            "Can the demo use real customer data?",
            "",
            "",
            9000,
        ),
        it(
            "fyi",
            "",
            "Build Bot",
            "Build 412",
            "Build 412 shipped; two flaky tests quarantined.",
            "",
            "",
            30000,
        ),
        it(
            "new",
            "",
            "Sam Ortiz",
            "Coffee next week?",
            "",
            "",
            "",
            20000,
        ),
        it(
            "fyi",
            "",
            "Finance",
            "Invoice #2231",
            "Invoice #2231 was paid.",
            "",
            "",
            90000,
        ),
        it(
            "filed",
            "receipts",
            "Store",
            "Your receipt",
            "",
            "",
            "",
            100000,
        ),
        it(
            "filed",
            "newsletters",
            "Weekly",
            "This week",
            "",
            "",
            "",
            110000,
        ),
        it(
            "filed",
            "newsletters",
            "Digest",
            "Digest",
            "",
            "",
            "",
            120000,
        ),
        it(
            "filed",
            "alerts",
            "Monitor",
            "Disk at 80%",
            "",
            "",
            "",
            130000,
        ),
    ];
    let v = serde_json::json!({"accounts": if std::env::var("POST_MODE").as_deref() == Ok("empty") { vec![] } else { vec!["me@x"] }, "agent": "Claude", "busy": std::env::var("POST_BUSY").unwrap_or_default(), "offset": 0, "items": items.iter().map(|i| serde_json::json!({"id": i.id, "lane": i.lane, "kind": i.kind, "name": i.name, "addr": i.addr, "subject": i.subject, "date": i.date, "brief": i.brief, "due": i.due, "draft": i.draft, "seen": i.name != "Leo Brandt", "atts": if i.name == "Maya Okafor" { vec!["renewal-v3.pdf"] } else { vec![] }})).collect::<Vec<_>>()});
    m.query = std::env::var("POST_QUERY").ok();
    m.all = mode == Mode::All;
    m.state(&v);
    let body = "Hi,\n\nFollowing up on Tuesday's call. Legal is fine with the 36-month term as long as pricing holds at the current tier. Could you confirm by Friday so we can countersign before the quarter closes?\n\nAlso: do you want it to start on the 1st, or roll from the current end date?\n\nBest,\nMaya";
    if mode == Mode::Compose {
        m.fields = [
            "leo@northwind.example".into(),
            "Agenda for Tuesday".into(),
            "Hi Leo,\n\nHere's what I'd like to cover:\n".into(),
        ];
        (m.field, m.cursor) = (2, m.fields[2].len());
    }
    let (t, font) = (theme::Theme::load(), ink::font("").ok_or("no font")?);
    let (lw, lh, u) = (1280.0, 820.0, 2.0);
    let view = View {
        t: &t,
        font: &font,
        u,
        w: lw,
        h: lh,
        mode,
        accounts: m.accounts,
        agent: &m.agent,
        busy: &m.busy,
        err: "",
        offset: 0,
        now,
        rows: &m.rows,
        focus: m.focus,
        items: &m.items,
        filed: &m.filed,
        later: 2,
        sel: 0,
        body: Some(body),
        scroll: 0,
        edit: None,
        fields: &m.fields,
        field: m.field,
        cursor: m.cursor,
        hold: std::env::var("POST_HOLD")
            .ok()
            .and_then(|h| h.parse().ok())
            .unwrap_or(0.0),
        hover: None,
        phase: 0.3,
        help: std::env::var_os("POST_HELP").is_some(),
        query: m.query.as_deref(),
        undo: std::env::var_os("POST_UNDO").is_some(),
        unsorted: m.unsorted,
    };
    let (w, h) = ((lw * u) as usize, (lh * u) as usize);
    let mut buf = vec![0u8; w * h * 4];
    paint::paint(
        &mut draw::Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &view,
    );
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        ppm.extend([px[2], px[1], px[0]]);
    }
    std::fs::write(out, ppm).map_err(|e| e.to_string())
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
        if let (Some(w), Some(h)) = c.new_size {
            self.size = (w.get() as i32, h.get() as i32);
        }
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
                ..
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
                app.keymap = xkb::Keymap::new_from_string(
                    &ctx,
                    s.trim_end_matches('\0').to_owned(),
                    xkb::KEYMAP_FORMAT_TEXT_V1,
                    xkb::KEYMAP_COMPILE_NO_FLAGS,
                )
                .map(|km| xkb::State::new(&km));
            }
            Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(st) = &mut app.keymap {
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
                            .is_some_and(|s| s.get_keymap().key_repeats(kc));
                    app.held = repeats.then(|| {
                        (
                            kc,
                            Instant::now() + Duration::from_millis(app.rate.1 as u64),
                        )
                    });
                    app.key(kc, false);
                } else {
                    if app.held.is_some_and(|h| h.0 == kc) {
                        app.held = None;
                    }
                    // Letting go of Enter before Send is full cancels it.
                    let sym = app.keymap.as_ref().map(|s| s.key_get_one_sym(kc));
                    if matches!(sym, Some(Keysym::Return | Keysym::KP_Enter)) {
                        app.stop_hold();
                    }
                }
            }
            Event::Leave { .. } => {
                app.held = None;
                app.stop_hold();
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
                    let h = self
                        .hits
                        .iter()
                        .rev()
                        .find(|x| inside(x.0, self.pos))
                        .map(|x| x.1);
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
                        if h != Some(Hit::Send) {
                            self.stop_hold();
                        }
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.hover = None;
                    self.stop_hold();
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.stop_hold(),
                PointerEventKind::Axis { vertical, .. } => {
                    let d = vertical.discrete.signum() * 3;
                    let d = if d == 0 {
                        (vertical.absolute / 10.0) as i32
                    } else {
                        d
                    };
                    self.m.scroll = (self.m.scroll as i32 + d).max(0) as usize;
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
