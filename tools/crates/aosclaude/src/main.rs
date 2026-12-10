//! `aosclaude`: Claude Code in an Agent OS window.
//!
//! The window drives the `claude` CLI in its SDK mode (stream-json over
//! stdio), so it has every Claude Code feature the CLI has: sessions,
//! tools, permission prompts, plan mode, questions, models, effort, MCP,
//! slash commands and skills. Single-threaded: it blocks in poll(2) on the
//! Wayland socket and the CLI's pipes, and draws only when something
//! changed and the compositor asks for a frame (nothing while hidden).

mod chat;
mod draw;
mod lay;
mod md;
mod proto;
mod sessions;
mod tabs;
mod text;
mod theme;
mod ui;

use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use cosmic_text::{Action, Attrs, Buffer, Cursor, Edit, Editor, Metrics, Motion, Selection, Shaping, Wrap};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use smithay_client_toolkit::reexports::client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_data_device::WlDataDevice, wl_data_source::WlDataSource, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    data_device_manager::{
        DataDeviceManagerState, WritePipe,
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::{CopyPasteSource, DataSourceHandler},
    },
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers, RepeatInfo},
        pointer::{BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use chat::{Chat, Item, Kind};
use ui::{Hit, Menu, Pt};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: aosclaude [DIR] [PROMPT] [--resume ID] | --preview FILE.ppm | --version

Claude Code in an Agent OS window, working in DIR (default: the current
folder), starting with PROMPT if given.
  --resume ID      continue a past session of DIR
  --preview FILE   render a sample conversation to a PPM image (no Wayland needed)
";

const TEXT_MIMES: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"];

fn main() -> ExitCode {
    let mut dir = None;
    let mut prompt = None;
    let mut resume = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--preview" => {
                let out = args.next().unwrap_or_else(|| "aosclaude.ppm".into());
                return report(ui::preview(&out));
            }
            "--resume" => resume = args.next(),
            "-V" | "--version" => {
                println!("aosclaude {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            d if dir.is_none() && std::path::Path::new(d).is_dir() => dir = Some(d.to_owned()),
            p => prompt = Some(p.to_owned()),
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let here = std::env::current_dir().map(|p| p.to_string_lossy().into_owned());
    // Opened from the desktop (in ~), pick up in the folder last worked in.
    let mut restore = false;
    let cwd = match dir.and_then(|d| std::fs::canonicalize(d).ok()) {
        Some(d) => d.to_string_lossy().into_owned(),
        None => match here {
            Ok(h) if h != home => h,
            _ => {
                // Opened from the desktop: bring back the last tabs.
                restore = resume.is_none() && prompt.is_none();
                sessions::folders().into_iter().next().unwrap_or(home)
            }
        },
    };
    report(run(cwd, resume, prompt, restore))
}

/// Run a helper without waiting, and reap it so it leaves no zombie.
fn run_bg(c: &mut Command) {
    if let Ok(mut ch) = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        std::thread::spawn(move || ch.wait());
    }
}

fn report(r: Res<()>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aosclaude: {e}");
            ExitCode::FAILURE
        }
    }
}

pub struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    data: Option<DataDeviceManagerState>,
    device: Option<DataDevice>,
    source: Option<CopyPasteSource>,
    /// What we put on the clipboard.
    clip: String,
    /// A paste being read: the pipe, the bytes so far, the type.
    paste: Option<(OwnedFd, Vec<u8>, String)>,
    configured: bool,
    frame_wait: bool,
    serial: u32,
    qh: QueueHandle<App>,
    st: St,
}

/// Everything but the Wayland objects: what the window shows and does.
pub struct St {
    /// Window size in surface units, and the output scale.
    pub size: (i32, i32),
    pub scale: i32,
    pub dirty: bool,
    exit: bool,

    mods: Modifiers,
    repeat: Option<(KeyEvent, Instant)>,
    rate: (u64, u64),
    pub focused: bool,
    /// Pointer position in buffer pixels.
    pub pos: (f32, f32),
    pub hover: Option<Hit>,
    dragging: u8,
    clicks: (Instant, u8),

    pub fonts: text::Fonts,
    pub theme: theme::Theme,
    theme_time: Option<std::time::SystemTime>,
    pub zoom: f32,

    pub chat: Chat,
    claude: Option<proto::Claude>,
    pub cwd: String,
    pub editor: Editor<'static>,
    pub images: Vec<(String, String)>,
    history: Vec<String>,
    hist: Option<usize>,

    pub laid: Vec<Option<lay::Laid>>,
    pub item_y: Vec<f32>,
    pub area: (f32, f32, f32, f32),
    pub input: (f32, f32, f32, f32),
    pub scroll: f32,
    pub scroll_to: f32,
    pub follow: bool,
    pub total: f32,
    pub sel: Option<(Pt, Pt)>,
    pub hits: Vec<(ui::Rect, Hit)>,
    pub menu: Option<Menu>,
    pub menu_sel: usize,
    pub sessions: Vec<sessions::Session>,
    pub folders: Vec<String>,
    pub comp_sel: usize,
    /// Every tab; the active one's state is in the fields above.
    pub tabs: Vec<tabs::Tab>,
    pub cur: usize,
    next_uid: u32,
    calls: Vec<tabs::Call>,
    tick: Instant,
    spun: Instant,
    pub spin: usize,

    /// Asks for the Wayland side: a clipboard text, a paste, a title, a cursor.
    want_clip: Option<String>,
    want_paste: bool,
    title: Option<String>,
    icon: CursorIcon,
}

impl St {
    pub fn new(cwd: String) -> Self {
        let mut st = Self::bare(cwd);
        st.chat.meta.model = ui::setting("model");
        let t = st.blank_tab(String::new());
        st.tabs.push(t);
        st
    }

    fn bare(cwd: String) -> Self {
        let mut fonts = text::Fonts::load();
        let mut editor = Editor::new(Buffer::new(&mut fonts.fs, Metrics::new(15.0, 24.0)));
        editor.with_buffer_mut(|b| b.set_wrap(Wrap::WordOrGlyph));
        St {
            size: (900, 1000),
            scale: 1,
            dirty: true,
            exit: false,
            mods: Modifiers::default(),
            repeat: None,
            rate: (400, 30),
            focused: true,
            pos: (0.0, 0.0),
            hover: None,
            dragging: 0,
            clicks: (Instant::now(), 0),
            fonts,
            theme: theme::Theme::load(),
            theme_time: theme::Theme::mtime(),
            zoom: ui::load_zoom(),
            chat: Chat::default(),
            claude: None,
            cwd,
            editor,
            images: Vec::new(),
            history: Vec::new(),
            hist: None,
            laid: Vec::new(),
            item_y: Vec::new(),
            area: (0.0, 0.0, 0.0, 0.0),
            input: (0.0, 0.0, 0.0, 0.0),
            scroll: 0.0,
            scroll_to: 0.0,
            follow: true,
            total: 0.0,
            sel: None,
            hits: Vec::new(),
            menu: None,
            menu_sel: 0,
            sessions: Vec::new(),
            folders: Vec::new(),
            comp_sel: 0,
            tabs: Vec::new(),
            cur: 0,
            next_uid: 0,
            calls: Vec::new(),
            tick: Instant::now(),
            spun: Instant::now(),
            spin: 0,
            want_clip: None,
            want_paste: false,
            title: None,
            icon: CursorIcon::Default,
        }
    }
}

fn run(cwd: String, resume: Option<String>, prompt: Option<String>, restore: bool) -> Res<()> {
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
    window.set_app_id("aosclaude");
    window.set_title("Claude");
    window.set_min_size(Some((360, 280)));
    window.commit();

    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        output: OutputState::new(&globals, &qh),
        pool: SlotPool::new(1920 * 1080 * 4, &shm)?,
        data: DataDeviceManagerState::bind(&globals, &qh).ok(),
        compositor,
        shm,
        window,
        pointer: None,
        keyboard: None,
        device: None,
        source: None,
        clip: String::new(),
        paste: None,
        configured: false,
        frame_wait: false,
        serial: 0,
        qh: qh.clone(),
        st: St::new(cwd),
    };
    if !(restore && app.st.restore()) {
        app.st.start(resume.as_deref());
    }
    if let Some(p) = prompt {
        app.st.set_text(&p);
        app.st.submit();
    }

    while !app.st.exit {
        queue.dispatch_pending(&mut app)?;
        app.effects();
        app.st.tick_step();
        if app.st.dirty && !app.frame_wait {
            app.draw(&qh);
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let timeout = app.st.timeout();
        let (wl, ready, paste) = {
            let wl_fd = guard.connection_fd();
            let mut fds = vec![PollFd::new(&wl_fd, PollFlags::IN)];
            let pipes = app.st.pipes();
            for (_, c) in &pipes {
                let (o, e) = c.fds();
                fds.push(PollFd::new(o, PollFlags::IN));
                fds.push(PollFd::new(e, PollFlags::IN));
            }
            if let Some(p) = &app.paste {
                fds.push(PollFd::new(&p.0, PollFlags::IN));
            }
            let ts = timeout.map(|d| Timespec {
                tv_sec: d.as_secs() as i64,
                tv_nsec: d.subsec_nanos() as i64,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            let ready: Vec<usize> = (0..pipes.len()).filter(|&k| r(1 + 2 * k) || r(2 + 2 * k)).map(|k| pipes[k].0).collect();
            (r(0), ready, app.paste.is_some() && r(1 + 2 * pipes.len()))
        };
        if wl {
            if let Err(e) = guard.read() {
                use smithay_client_toolkit::reexports::client::backend::WaylandError;
                if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock) {
                    return Err(e.into());
                }
            }
        } else {
            drop(guard);
        }
        // Tabs can close while others are read: go by id.
        let uids: Vec<u32> = ready.iter().map(|&i| app.st.tabs[i].uid).collect();
        for u in uids {
            if let Some(i) = app.st.tabs.iter().position(|t| t.uid == u) {
                app.st.read_tab(i);
            }
        }
        if paste {
            app.read_paste();
        }
    }
    app.st.save_tabs();
    Ok(())
}

impl St {
    pub fn k(&self) -> f32 {
        self.scale as f32 * self.zoom
    }

    /// Start (or restart) the CLI for `cwd`, resuming `id` if given.
    fn start(&mut self, id: Option<&str>) {
        self.claude = None;
        // A new session keeps the model and effort picked in this window.
        let (model, effort) = (self.chat.meta.model.clone(), self.chat.meta.effort.clone());
        self.chat = Chat::default();
        self.chat.meta.model = model;
        self.chat.meta.effort = effort;
        self.laid.clear();
        self.sel = None;
        self.follow = true;
        if let Some(id) = id {
            sessions::load(&self.cwd, id, &mut self.chat);
            self.chat.meta.session = id.into();
        }
        let name = self.cwd.rsplit('/').next().unwrap_or("");
        self.title = Some(format!("Claude · {name}"));
        self.dirty = true;
    }

    fn spawn(&mut self) {
        let m = &self.chat.meta;
        let resume = (!m.session.is_empty()).then_some(m.session.as_str());
        match proto::Claude::spawn(&self.cwd, resume, &m.model, &m.effort, &m.mode, &self.spawn_args()) {
            Ok(c) => self.claude = Some(c),
            Err(e) => self.chat.note(
                Kind::Error,
                format!("Could not start Claude Code (`claude`): {e}. Install it with install.sh."),
            ),
        }
    }

    fn read_claude(&mut self) {
        let Some(c) = &mut self.claude else { return };
        let (lines, alive) = c.read();
        for v in lines {
            match v["type"].as_str() {
                Some("control_response") => self.control_reply(&v["response"]),
                Some("control_request") => {
                    let sub = v["request"]["subtype"].as_str().unwrap_or("");
                    // Our own coordinator tools need no approval.
                    if sub == "can_use_tool" && self.tabs[self.cur].coord && v["request"]["tool_name"].as_str().is_some_and(|n| n.starts_with("mcp__aos__")) {
                        let r = json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":{"behavior":"allow","updatedInput":v["request"]["input"]}}});
                        if let Some(c) = &mut self.claude {
                            c.send(&r.to_string());
                        }
                    } else if sub == "can_use_tool" {
                        self.chat.apply(&v, false);
                    } else if sub == "mcp_message" && self.tabs[self.cur].coord && v["request"]["server_name"] == "aos" {
                        self.mcp(self.tabs[self.cur].uid, &v);
                    } else {
                        // Hooks and elicitations we don't register for: refuse cleanly.
                        let id = v["request_id"].as_str().unwrap_or("");
                        let r = match sub {
                            "elicitation" => json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{"action":"decline"}}}),
                            _ => json!({"type":"control_response","response":{"subtype":"error","request_id":id,"error":format!("aosclaude does not handle {sub}")}}),
                        };
                        if let Some(c) = &mut self.claude {
                            c.send(&r.to_string());
                        }
                        if sub == "elicitation" {
                            let srv = v["request"]["mcp_server_name"].as_str().unwrap_or("An MCP server");
                            self.chat.note(Kind::Note, format!("{srv} asked for input; declined (answer it in a terminal session)."));
                        }
                    }
                }
                _ => self.chat.apply(&v, false),
            }
        }
        if !alive {
            let err = self.claude.take().map(|mut c| std::mem::take(&mut c.stderr)).unwrap_or_default();
            self.chat.busy = false;
            self.chat.asks.clear();
            let tail: Vec<&str> = err.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
            let why = if tail.is_empty() { String::new() } else { format!(":\n{}", tail.join("\n")) };
            self.chat.note(Kind::Error, format!("Claude Code stopped{why}\nSend a message to start it again."));
        }
        if let Some(n) = self.chat.notify.take()
            && !self.focused
        {
            run_bg(Command::new("notify-send").args(["-a", "Claude", "Claude", &n]));
        }
        self.dirty = true;
    }

    fn control_reply(&mut self, r: &Value) {
        let id = r["request_id"].as_str().unwrap_or("");
        let Some(what) = self.claude.as_mut().and_then(|c| c.answered(id)) else {
            return;
        };
        if r["subtype"] == "error" {
            let e = r["error"].as_str().unwrap_or("refused");
            self.chat.note(Kind::Error, format!("{what}: {e}"));
            return;
        }
        let v = &r["response"];
        let m = &mut self.chat.meta;
        match what {
            "initialize" => {
                m.commands = v["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let s = |k| c[k].as_str().unwrap_or("").to_owned();
                        (s("name"), s("description"))
                    })
                    .collect();
                m.models = v["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| {
                        let s = |k| x[k].as_str().unwrap_or("").to_owned();
                        chat::Model {
                            value: s("value"),
                            resolved: s("resolvedModel"),
                            name: s("displayName"),
                            desc: s("description"),
                            auto: x["supportsAutoMode"].as_bool() == Some(true),
                            efforts: x["supportedEffortLevels"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|e| e.as_str().map(str::to_owned))
                                .collect(),
                        }
                    })
                    .collect();
                if let Some(p) = v["current_permission_mode"].as_str() {
                    m.mode = p.into();
                }
                if m.effort.is_empty() {
                    m.effort = ui::setting("effortLevel");
                }
                if m.version.is_empty() {
                    m.version = v["claude_code_version"].as_str().unwrap_or("").into();
                }
            }
            "mcp_status" => {
                m.mcp = v["mcpServers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| {
                        let s = |k| x[k].as_str().unwrap_or("").to_owned();
                        (s("name"), s("status"))
                    })
                    .collect();
            }
            "mcp_toggle" | "mcp_reconnect" => self.control("mcp_status", json!({})),
            _ => {}
        }
        self.dirty = true;
    }

    pub fn control(&mut self, what: &'static str, v: Value) {
        if self.claude.is_none() {
            self.spawn();
        }
        if let Some(c) = &mut self.claude {
            c.control(what, v);
        }
    }

    fn timeout(&self) -> Option<Duration> {
        let mut t: Option<Duration> = None;
        let mut min = |d: Duration| t = Some(t.map_or(d, |x| x.min(d)));
        if let Some((_, at)) = &self.repeat {
            min(at.saturating_duration_since(Instant::now()));
        }
        if (self.scroll - self.scroll_to).abs() > 0.5 {
            min(Duration::from_millis(8));
        }
        if self.chat.busy {
            min(Duration::from_millis(120));
        }
        t
    }

    /// Time-driven work: key repeat, smooth scroll, the busy spinner.
    fn tick_step(&mut self) {
        let now = Instant::now();
        let dt = (now - self.tick).as_secs_f32().min(0.05);
        self.tick = now;
        if let Some((ev, at)) = self.repeat.clone()
            && now >= at
        {
            self.repeat = Some((ev.clone(), now + Duration::from_millis(1000 / self.rate.1.max(1))));
            self.key(ev);
        }
        if (self.scroll - self.scroll_to).abs() > 0.5 {
            self.scroll += (self.scroll_to - self.scroll) * (1.0 - (-dt * 22.0).exp());
            self.dirty = true;
        } else if self.scroll != self.scroll_to {
            self.scroll = self.scroll_to;
            self.dirty = true;
        }
        if self.chat.busy && now.duration_since(self.spun) >= Duration::from_millis(110) {
            self.spin = self.spin.wrapping_add(1);
            self.spun = now;
            self.dirty = true;
        }
    }

    // ---- input -------------------------------------------------------

    pub fn text(&self) -> String {
        self.editor.with_buffer(|b| {
            b.lines.iter().map(|l| l.text()).collect::<Vec<_>>().join("\n")
        })
    }

    pub fn set_text(&mut self, t: &str) {
        self.editor.with_buffer_mut(|b| b.set_text(t, &Attrs::new(), Shaping::Advanced, None));
        self.editor.set_selection(Selection::None);
        let last = t.lines().count().max(1) - 1;
        let len = t.lines().last().map_or(0, str::len);
        self.editor.set_cursor(Cursor::new(if t.ends_with('\n') { last + 1 } else { last }, if t.ends_with('\n') { 0 } else { len }));
    }

    fn act(&mut self, a: Action) {
        self.editor.action(&mut self.fonts.fs, a);
        self.dirty = true;
    }

    /// Move the cursor, extending the selection when Shift is held.
    fn motion(&mut self, m: Motion) {
        if self.mods.shift {
            if self.editor.selection() == Selection::None {
                let c = self.editor.cursor();
                self.editor.set_selection(Selection::Normal(c));
            }
        } else {
            self.editor.set_selection(Selection::None);
        }
        self.act(Action::Motion(m));
    }

    fn insert(&mut self, s: &str) {
        self.editor.delete_selection();
        self.editor.insert_string(s, None);
        self.hist = None;
        self.comp_sel = 0;
        self.dirty = true;
    }

    fn key(&mut self, ev: KeyEvent) {
        self.dirty = true;
        // Claude Code starts once the tab is used: typing in it is the sign.
        if self.claude.is_none() {
            self.spawn();
        }
        let ctrl = self.mods.ctrl;
        let k = ev.keysym;
        let comp = self.completions();
        // Menus take the arrows, Enter and Esc.
        if self.menu.is_some() {
            let n = self.menu_len();
            match k {
                Keysym::Escape => self.menu = None,
                Keysym::Up => self.menu_sel = self.menu_sel.saturating_sub(1),
                Keysym::Down => self.menu_sel = (self.menu_sel + 1).min(n.saturating_sub(1)),
                Keysym::Return | Keysym::KP_Enter => {
                    let i = self.menu_sel;
                    self.pick(i);
                }
                _ => {}
            }
            return;
        }
        if ctrl {
            match k.key_char().map(|c| c.to_ascii_lowercase()) {
                Some('c') => return self.copy(),
                Some('x') => {
                    if let Some(s) = self.editor.copy_selection() {
                        self.editor.delete_selection();
                        self.want_clip = Some(s);
                    }
                    return;
                }
                Some('v') => {
                    self.want_paste = true;
                    return;
                }
                Some('a') => {
                    self.editor.set_cursor(Cursor::new(0, 0));
                    self.editor.set_selection(Selection::Normal(Cursor::new(0, 0)));
                    let last = self.editor.with_buffer(|b| (b.lines.len() - 1, b.lines.last().map_or(0, |l| l.text().len())));
                    self.editor.set_cursor(Cursor::new(last.0, last.1));
                    return;
                }
                Some('n' | 't') => {
                    self.open(self.cwd.clone(), None, false, true);
                    return;
                }
                Some('w') => return self.close(self.cur),
                Some(d @ '1'..='9') => {
                    let p = self.project_tabs();
                    if let Some(&i) = p.get(d as usize - '1' as usize) {
                        self.switch(i);
                    }
                    return;
                }
                Some('o') => return self.open_menu(Menu::Sessions),
                Some('=' | '+') => return self.set_zoom(self.zoom + 0.1),
                Some('-') => return self.set_zoom(self.zoom - 0.1),
                Some('0') => return self.set_zoom(1.0),
                _ => {}
            }
        }
        match k {
            Keysym::Tab | Keysym::ISO_Left_Tab if ctrl => {
                let p = self.project_tabs();
                if let Some(at) = p.iter().position(|&i| i == self.cur) {
                    let n = p.len();
                    self.switch(p[if k == Keysym::Tab { (at + 1) % n } else { (at + n - 1) % n }]);
                }
            }
            Keysym::ISO_Left_Tab => self.cycle_mode(),
            Keysym::Tab if !comp.is_empty() => self.complete(&comp),
            Keysym::Escape => {
                if self.sel.is_some() {
                    self.sel = None;
                } else if !self.chat.asks.is_empty() {
                    self.deny(0, "The user said no.", true);
                } else if self.chat.busy {
                    self.control("interrupt", json!({}));
                }
            }
            Keysym::Return | Keysym::KP_Enter => {
                if self.mods.shift || self.mods.alt {
                    self.act(Action::Enter);
                } else if !comp.is_empty() && !self.text().contains(' ') {
                    self.complete(&comp);
                    self.submit();
                } else {
                    self.submit();
                }
            }
            Keysym::Up if !comp.is_empty() => self.comp_sel = self.comp_sel.saturating_sub(1),
            Keysym::Down if !comp.is_empty() => self.comp_sel = (self.comp_sel + 1).min(comp.len() - 1),
            Keysym::Up | Keysym::Down if self.browse(k == Keysym::Up) => {}
            Keysym::Up => self.motion(Motion::Up),
            Keysym::Down => self.motion(Motion::Down),
            Keysym::Left => self.motion(if ctrl { Motion::LeftWord } else { Motion::Left }),
            Keysym::Right => self.motion(if ctrl { Motion::RightWord } else { Motion::Right }),
            Keysym::Home if ctrl => self.scroll_by(-1e9),
            Keysym::End if ctrl => self.scroll_by(1e9),
            Keysym::Home => self.motion(Motion::Home),
            Keysym::End => self.motion(Motion::End),
            Keysym::Page_Up => self.scroll_by(-(self.area.3 * 0.85)),
            Keysym::Page_Down => self.scroll_by(self.area.3 * 0.85),
            Keysym::BackSpace => {
                if ctrl && self.editor.selection() == Selection::None {
                    let c = self.editor.cursor();
                    self.editor.set_selection(Selection::Normal(c));
                    self.editor.action(&mut self.fonts.fs, Action::Motion(Motion::PreviousWord));
                }
                self.act(Action::Backspace);
            }
            Keysym::Delete => {
                if ctrl && self.editor.selection() == Selection::None {
                    let c = self.editor.cursor();
                    self.editor.set_selection(Selection::Normal(c));
                    self.editor.action(&mut self.fonts.fs, Action::Motion(Motion::NextWord));
                }
                self.act(Action::Delete);
            }
            _ => {
                if let Some(t) = ev.utf8.filter(|t| !ctrl && t.chars().all(|c| !c.is_control())) {
                    self.insert(&t);
                }
            }
        }
    }

    /// Prompt history on Up/Down when the input is empty or being browsed.
    fn browse(&mut self, up: bool) -> bool {
        if self.history.is_empty() || (self.hist.is_none() && (!up || !self.text().is_empty())) {
            return false;
        }
        let n = self.history.len();
        let next = match (self.hist, up) {
            (None, _) => Some(n - 1),
            (Some(0), true) => Some(0),
            (Some(i), true) => Some(i - 1),
            (Some(i), false) if i + 1 < n => Some(i + 1),
            (Some(_), false) => None,
        };
        self.hist = next;
        let t = next.map(|i| self.history[i].clone()).unwrap_or_default();
        self.set_text(&t);
        true
    }

    /// Slash commands matching what's typed: (name, description).
    pub fn completions(&self) -> Vec<(String, String)> {
        let t = self.text();
        let Some(q) = t.strip_prefix('/') else {
            return Vec::new();
        };
        if q.contains(char::is_whitespace) {
            return Vec::new();
        }
        let q = q.to_lowercase();
        let local = [
            ("new", "Start a new thread in a tab"),
            ("clear", "Start this tab over"),
            ("coordinator", "Open the project's coordinator"),
            ("resume", "Resume a past session"),
            ("cd", "Work in another folder"),
            ("model", "Choose the model"),
            ("quit", "Close this window"),
        ];
        let mut v: Vec<(String, String)> = local
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .chain(self.chat.meta.commands.iter().cloned())
            .filter(|(n, _)| n.to_lowercase().starts_with(&q))
            .collect();
        v.dedup_by(|a, b| a.0 == b.0);
        v.truncate(8);
        v
    }

    fn complete(&mut self, comp: &[(String, String)]) {
        if let Some((n, _)) = comp.get(self.comp_sel.min(comp.len() - 1)) {
            self.set_text(&format!("/{n} "));
        }
        self.comp_sel = 0;
    }

    fn submit(&mut self) {
        let t = self.text().trim().to_owned();
        if !self.chat.asks.is_empty() {
            let tool = self.chat.asks[0].tool.clone();
            match tool.as_str() {
                "AskUserQuestion" => {
                    if !t.is_empty() {
                        let a = &mut self.chat.asks[0];
                        if let Some(q) = (0..a.other.len()).find(|&q| a.other[q].is_empty() && !a.picks[q].contains(&true)) {
                            a.other[q] = t;
                        }
                        self.set_text("");
                    }
                    if ui::answered(&self.chat.asks[0]) {
                        self.answer_questions(0);
                    }
                }
                // Approving takes Ctrl+Enter (or a click): a stray Enter in a
                // window that just took focus must never run a tool.
                _ if t.is_empty() && !self.mods.ctrl => {}
                "ExitPlanMode" if t.is_empty() => self.plan(0, Some("acceptEdits")),
                _ if t.is_empty() => self.allow(0, false),
                _ => {
                    self.deny(0, &t, false);
                    self.set_text("");
                }
            }
            return;
        }
        if t.is_empty() && self.images.is_empty() {
            return;
        }
        if let Some(cmd) = t.strip_prefix('/') {
            let (name, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
            let done = match name {
                "new" => {
                    self.open(self.cwd.clone(), None, false, true);
                    true
                }
                "clear" => {
                    self.start(None);
                    true
                }
                "coordinator" => {
                    self.coordinator();
                    true
                }
                "resume" => {
                    self.open_menu(Menu::Sessions);
                    true
                }
                "model" if arg.is_empty() => {
                    self.open_menu(Menu::Model);
                    true
                }
                "quit" | "exit" => {
                    self.exit = true;
                    true
                }
                "cd" => {
                    let home = std::env::var("HOME").unwrap_or_default();
                    let p = arg.trim().replacen('~', &home, 1);
                    let p = if p.is_empty() { home } else { p };
                    let p = std::path::Path::new(&self.cwd).join(p);
                    match std::fs::canonicalize(&p) {
                        Ok(d) if d.is_dir() => {
                            self.cwd = d.to_string_lossy().into_owned();
                            self.start(None);
                        }
                        _ => self.chat.note(Kind::Error, format!("No such folder: {}", p.display())),
                    }
                    true
                }
                _ => false,
            };
            if done {
                self.set_text("");
                self.dirty = true;
                return;
            }
        }
        let images = std::mem::take(&mut self.images);
        self.history.retain(|h| h != &t);
        if !t.is_empty() {
            self.history.push(t.clone());
        }
        self.hist = None;
        self.set_text("");
        self.send(t, images);
    }

    /// A user turn to this tab's session.
    pub fn send(&mut self, t: String, images: Vec<(String, String)>) {
        if self.claude.is_none() {
            self.spawn();
        }
        if let Some(c) = &mut self.claude {
            c.user(&t, &images);
        }
        if self.chat.meta.title.is_empty() && !t.starts_with('/') {
            self.chat.meta.title = t.lines().next().unwrap_or("").chars().take(80).collect();
        }
        let mut it = Item::new(Kind::User, t);
        it.images = images.len();
        self.chat.push(it);
        self.chat.busy = true;
        self.follow = true;
        self.dirty = true;
    }

    // ---- answers to Claude Code's questions ------------------------

    fn reply(&mut self, i: usize, resp: Value) {
        if i >= self.chat.asks.len() {
            return;
        }
        let line = self.chat.answer(i, resp);
        if let Some(c) = &mut self.claude {
            c.send(&line);
        }
        self.dirty = true;
    }

    /// The ask, once it has been on screen long enough to have been read: a
    /// click or key aimed at what was there before never approves it.
    fn seen(&self, i: usize) -> Option<&chat::Ask> {
        self.chat.asks.get(i).filter(|a| a.at.elapsed() > Duration::from_millis(600))
    }

    pub fn allow(&mut self, i: usize, always: bool) {
        let Some(a) = self.seen(i) else { return };
        let mut r = json!({"behavior": "allow", "updatedInput": a.input});
        if always && let Some(s) = ui::always(a) {
            if s["type"] == "setMode"
                && let Some(m) = s["mode"].as_str()
            {
                self.chat.meta.mode = m.into();
            }
            r["updatedPermissions"] = json!([s]);
        }
        self.reply(i, r);
    }

    pub fn deny(&mut self, i: usize, why: &str, stop: bool) {
        self.reply(i, json!({"behavior": "deny", "message": why, "interrupt": stop}));
    }

    pub fn plan(&mut self, i: usize, mode: Option<&str>) {
        let Some(a) = self.seen(i) else { return };
        let Some(mode) = mode else {
            return self.deny(i, "The user wants to keep planning.", false);
        };
        let r = json!({
            "behavior": "allow",
            "updatedInput": a.input,
            "updatedPermissions": [{"type": "setMode", "mode": mode, "destination": "session"}]
        });
        self.chat.meta.mode = mode.into();
        self.reply(i, r);
    }

    pub fn answer_questions(&mut self, i: usize) {
        let Some(a) = self.seen(i) else { return };
        let mut answers = serde_json::Map::new();
        for (q, qv) in a.input["questions"].as_array().into_iter().flatten().enumerate() {
            let mut picked: Vec<String> = qv["options"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(o, _)| a.picks[q].get(*o) == Some(&true))
                .filter_map(|(_, o)| o["label"].as_str().map(str::to_owned))
                .collect();
            if !a.other[q].is_empty() {
                picked.push(a.other[q].clone());
            }
            let key = qv["question"].as_str().unwrap_or("").to_owned();
            answers.insert(key, picked.join(", ").into());
        }
        let r = json!({
            "behavior": "allow",
            "updatedInput": {"questions": a.input["questions"], "answers": answers}
        });
        self.reply(i, r);
    }

    pub fn pick_option(&mut self, i: usize, q: usize, o: usize) {
        let Some(a) = self.chat.asks.get_mut(i) else { return };
        let multi = a.input["questions"][q]["multiSelect"].as_bool() == Some(true);
        if let Some(p) = a.picks.get_mut(q) {
            let was = p.get(o).copied().unwrap_or(false);
            if !multi {
                p.iter_mut().for_each(|x| *x = false);
            }
            if let Some(x) = p.get_mut(o) {
                *x = !was || !multi;
            }
            a.other[q].clear();
        }
        // A lone single-choice question is answered by its pick.
        if !multi && a.picks.len() == 1 {
            self.answer_questions(i);
        }
        self.dirty = true;
    }

    // ---- session settings ------------------------------------------

    pub fn modes(&self) -> Vec<(&'static str, &'static str)> {
        let mut v = vec![
            ("default", "Ask before edits"),
            ("acceptEdits", "Accept edits"),
            ("plan", "Plan mode"),
        ];
        if self.chat.meta.auto_ok() {
            v.push(("auto", "Auto mode"));
        }
        v
    }

    fn cycle_mode(&mut self) {
        let modes = self.modes();
        let i = modes.iter().position(|m| m.0 == self.chat.meta.mode).map_or(0, |i| (i + 1) % modes.len());
        self.set_mode(modes[i].0);
    }

    pub fn set_mode(&mut self, m: &str) {
        self.chat.meta.mode = m.into();
        self.control("set_permission_mode", json!({"mode": m}));
        self.dirty = true;
    }

    pub fn set_model(&mut self, m: &str) {
        self.chat.meta.model = m.into();
        self.control("set_model", json!({"model": m}));
    }

    pub fn set_effort(&mut self, e: &str) {
        self.chat.meta.effort = e.into();
        self.control("apply_flag_settings", json!({"settings": {"effortLevel": e}}));
    }

    fn set_zoom(&mut self, z: f32) {
        self.zoom = (z * 10.0).round().clamp(6.0, 25.0) / 10.0;
        ui::save_zoom(self.zoom);
        self.fonts.reset();
        self.laid.clear();
        self.dirty = true;
    }

    pub fn open_menu(&mut self, m: Menu) {
        match m {
            Menu::Sessions => self.sessions = sessions::list(&self.cwd),
            Menu::Folders => self.folders = sessions::folders(),
            Menu::Mcp => self.control("mcp_status", json!({})),
            Menu::Model | Menu::Effort | Menu::Mode if self.claude.is_none() => self.spawn(),
            _ => {}
        }
        self.menu = if self.menu == Some(m) { None } else { Some(m) };
        self.menu_sel = 0;
        self.dirty = true;
    }

    pub fn pick(&mut self, i: usize) {
        let Some(m) = self.menu.take() else { return };
        self.dirty = true;
        match m {
            Menu::Model => {
                if let Some(v) = self.chat.meta.models.get(i).map(|m| m.value.clone()) {
                    self.set_model(&v);
                }
            }
            Menu::Effort => {
                if let Some(e) = ui::efforts(&self.chat.meta).get(i).cloned() {
                    self.set_effort(&e);
                }
            }
            Menu::Mode => {
                if let Some(m) = self.modes().get(i).map(|m| m.0) {
                    self.set_mode(m);
                }
            }
            Menu::Mcp => {
                let Some((name, st)) = self.chat.meta.mcp.get(i).cloned() else { return };
                match st.as_str() {
                    "connected" => self.control("mcp_toggle", json!({"serverName": name, "enabled": false})),
                    "disabled" => self.control("mcp_toggle", json!({"serverName": name, "enabled": true})),
                    _ => self.control("mcp_reconnect", json!({"serverName": name})),
                }
                self.menu = Some(Menu::Mcp);
            }
            Menu::Sessions => match i {
                0 => {
                    self.open(self.cwd.clone(), None, false, true);
                }
                1 => self.open_menu(Menu::Folders),
                _ => {
                    if let Some(id) = self.sessions.get(i - 2).map(|s| s.id.clone()) {
                        match (0..self.tabs.len()).find(|&j| self.tab_chat(j).meta.session == id) {
                            Some(j) => self.switch(j),
                            None => {
                                self.open(self.cwd.clone(), Some(&id), false, true);
                            }
                        }
                    }
                }
            },
            // A project: its open tab, or a new thread there.
            Menu::Folders => {
                if let Some(f) = self.folders.get(i).cloned() {
                    match self.tab_where(|_, c| c == f) {
                        Some(j) => self.switch(j),
                        None => {
                            self.open(f, None, false, true);
                        }
                    }
                }
            }
        }
    }

    pub fn menu_len(&self) -> usize {
        match self.menu {
            Some(Menu::Model) => self.chat.meta.models.len(),
            Some(Menu::Effort) => ui::efforts(&self.chat.meta).len(),
            Some(Menu::Mode) => self.modes().len(),
            Some(Menu::Mcp) => self.chat.meta.mcp.len(),
            Some(Menu::Sessions) => self.sessions.len() + 2,
            Some(Menu::Folders) => self.folders.len(),
            None => 0,
        }
    }

    pub fn scroll_by(&mut self, d: f32) {
        let max = (self.total - self.area.3).max(0.0);
        self.scroll_to = (self.scroll_to + d).clamp(0.0, max);
        self.follow = self.scroll_to >= max - 1.0;
        self.dirty = true;
    }

    // ---- clipboard ---------------------------------------------------

    fn copy(&mut self) {
        let s = match &self.sel {
            Some((a, b)) => ui::selected_text(self, *a, *b),
            None => self.editor.copy_selection().unwrap_or_default(),
        };
        if !s.is_empty() {
            self.want_clip = Some(s);
        }
    }

    /// Pasted bytes arrived: an image to send, or text to insert.
    fn pasted(&mut self, mime: &str, data: &[u8]) {
        if mime.starts_with("image/") {
            if data.len() > 5 << 20 {
                self.chat.note(Kind::Error, "That image is over 5 MB; Claude can't take it.");
            } else {
                self.images.push((mime.to_owned(), ui::base64(data)));
            }
        } else {
            self.insert(&String::from_utf8_lossy(data).replace("\r\n", "\n"));
        }
        self.dirty = true;
    }



    // ---- pointer -----------------------------------------------------

    fn press(&mut self) {
        let now = Instant::now();
        let n = if now.duration_since(self.clicks.0) < Duration::from_millis(400) { self.clicks.1 % 3 + 1 } else { 1 };
        self.clicks = (now, n);
        let hit = ui::hit(&self.hits, self.pos);
        if self.menu.is_some() && !matches!(hit, Some(Hit::Pick(_) | Hit::Menu(_))) {
            self.menu = None;
            self.dirty = true;
            return;
        }
        self.dirty = true;
        match hit {
            Some(Hit::Input) => {
                self.sel = None;
                let (x, y) = ((self.pos.0 - self.input.0) as i32, (self.pos.1 - self.input.1) as i32);
                self.act(match n {
                    2 => Action::DoubleClick { x, y },
                    3 => Action::TripleClick { x, y },
                    _ => Action::Click { x, y },
                });
                self.dragging = 2;
            }
            Some(h) => self.click(h),
            None => {
                if let Some(p) = ui::point(self, self.pos) {
                    self.sel = Some((p, p));
                    self.dragging = 1;
                } else {
                    self.sel = None;
                }
            }
        }
    }

    fn click(&mut self, h: Hit) {
        match h {
            Hit::Toggle(i) => {
                if let Some(it) = self.chat.items.get_mut(i) {
                    it.open = !it.open;
                    self.chat.touch(i);
                }
            }
            Hit::More(i) => {
                if let Some(it) = self.chat.items.get_mut(i) {
                    it.full = true;
                    self.chat.touch(i);
                }
            }
            Hit::Copy(i, b) => {
                let s = self.laid.get(i).and_then(|l| l.as_ref()).and_then(|l| l.blocks.get(b)).and_then(|b| b.copy.clone());
                if let Some((s, _, _)) = s {
                    self.want_clip = Some(s);
                }
            }
            Hit::Menu(m) => self.open_menu(m),
            Hit::Comp(i) => {
                self.comp_sel = i;
                let comp = self.completions();
                self.complete(&comp);
            }
            Hit::Pick(i) => self.pick(i),
            Hit::New => {
                self.open(self.cwd.clone(), None, false, true);
            }
            Hit::Tab(i) => self.switch(i),
            Hit::Close(i) => self.close(i),
            Hit::Coord => self.coordinator(),
            Hit::Allow(i, always) => self.allow(i, always),
            Hit::Deny(i) => {
                let t = self.text().trim().to_owned();
                let why = if t.is_empty() { "The user said no." } else { &t };
                self.deny(i, why, t.is_empty());
                self.set_text("");
            }
            Hit::Plan(i, m) => self.plan(i, m),
            Hit::Opt(i, q, o) => self.pick_option(i, q, o),
            Hit::Submit(i) => self.answer_questions(i),
            Hit::Stop => self.control("interrupt", json!({})),
            Hit::Send => self.submit(),
            Hit::Unimage(i) => {
                if i < self.images.len() {
                    self.images.remove(i);
                }
            }
            Hit::Input => {}
        }
        self.dirty = true;
    }

    fn release(&mut self) {
        // A click on a link (no drag) opens it.
        if self.dragging == 1
            && let Some((a, b)) = self.sel
            && a == b
        {
            if let Some(url) = ui::link_at(self, a) {
                run_bg(Command::new("xdg-open").arg(url));
            }
            self.sel = None;
        }
        self.dragging = 0;
        self.dirty = true;
    }

    fn moved(&mut self) {
        match self.dragging {
            1 => {
                if let (Some(p), Some((a, _))) = (ui::point(self, self.pos), self.sel) {
                    self.sel = Some((a, p));
                }
                // Dragging past the edges scrolls.
                let (top, bot) = (self.area.1, self.area.1 + self.area.3);
                if self.pos.1 < top {
                    self.scroll_by(-(top - self.pos.1));
                } else if self.pos.1 > bot {
                    self.scroll_by(self.pos.1 - bot);
                }
                self.dirty = true;
            }
            2 => {
                let (x, y) = ((self.pos.0 - self.input.0) as i32, (self.pos.1 - self.input.1) as i32);
                self.act(Action::Drag { x, y });
            }
            _ => {}
        }
        let h = ui::hit(&self.hits, self.pos);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
        }
        self.icon = match h {
            Some(Hit::Input) => CursorIcon::Text,
            Some(_) => CursorIcon::Pointer,
            None if ui::in_rect(self.area, self.pos) => CursorIcon::Text,
            None => CursorIcon::Default,
        };
    }
}

impl App {
    /// Carry out what the state asked of Wayland.
    fn effects(&mut self) {
        if let Some(s) = self.st.want_clip.take() {
            self.set_clip(s);
        }
        if std::mem::take(&mut self.st.want_paste) {
            self.request_paste();
        }
        if let Some(t) = self.st.title.take() {
            self.window.set_title(t);
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let s = self.st.scale.max(1);
        let (w, h) = (self.st.size.0 * s, self.st.size.1 * s);
        let Ok((buffer, buf)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else {
            eprintln!("aosclaude: could not allocate a {w}x{h} buffer");
            return;
        };
        let mut c = draw::Canvas::new(buf, w as usize, h as usize);
        self.st.paint(&mut c);
        self.st.dirty = false;
        let surface = self.window.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        surface.frame(qh, smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()));
        self.frame_wait = true;
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
    }

    pub fn set_clip(&mut self, s: String) {
        self.clip = s;
        let (Some(dm), Some(dev)) = (&self.data, &self.device) else { return };
        let src = dm.create_copy_paste_source(&self.qh, TEXT_MIMES);
        src.set_selection(dev, self.serial);
        self.source = Some(src);
    }

    fn request_paste(&mut self) {
        let Some(offer) = self.device.as_ref().and_then(|d| d.data().selection_offer()) else {
            return;
        };
        let mime = offer.with_mime_types(|m| {
            m.iter()
                .find(|x| matches!(x.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif"))
                .or_else(|| m.iter().find(|x| TEXT_MIMES.contains(&x.as_str())))
                .cloned()
        });
        let Some(mime) = mime else { return };
        if let Ok(pipe) = offer.receive(mime.clone()) {
            let fd = OwnedFd::from(pipe);
            proto::nonblock(fd.as_fd());
            self.paste = Some((fd, Vec::new(), mime));
        }
    }

    fn read_paste(&mut self) {
        let Some((fd, buf, _)) = &mut self.paste else { return };
        let mut chunk = [0u8; 65536];
        loop {
            match rustix::io::read(&*fd, &mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(rustix::io::Errno::AGAIN) => return,
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => break,
            }
        }
        let (_, data, mime) = self.paste.take().unwrap();
        self.st.pasted(&mime, &data);
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, f: i32) {
        let st = &mut self.st;
        if f != st.scale {
            st.scale = f;
            st.fonts.reset();
            st.laid.clear();
            st.dirty = true;
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_wait = false;
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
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
        self.st.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, c: WindowConfigure, _: u32) {
        let st = &mut self.st;
        let (w, h) = c.new_size;
        st.size = (w.map_or(st.size.0, |v| v.get() as i32), h.map_or(st.size.1, |v| v.get() as i32));
        self.configured = true;
        self.frame_wait = false;
        st.dirty = true;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if self.device.is_none()
            && let Some(dm) = &self.data
        {
            self.device = Some(dm.get_data_device(qh, &seat));
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat
                .get_pointer_with_theme::<_, ()>(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::default())
                .ok();
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat.get_keyboard(qh, &seat, None).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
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

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, serial: u32, _: &[u32], _: &[Keysym]) {
        self.serial = serial;
        let st = &mut self.st;
        st.focused = true;
        // The day/night theme may have switched while we were away.
        let t = theme::Theme::mtime();
        if t != st.theme_time {
            st.theme_time = t;
            st.theme = theme::Theme::load();
            st.fonts.reset();
            st.laid.clear();
        }
        st.dirty = true;
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.st.focused = false;
        self.st.repeat = None;
        self.st.dirty = true;
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, ev: KeyEvent) {
        self.serial = serial;
        let st = &mut self.st;
        let once = matches!(ev.keysym, Keysym::Return | Keysym::KP_Enter | Keysym::Escape | Keysym::Tab | Keysym::ISO_Left_Tab)
            || (st.mods.ctrl && !matches!(ev.keysym, Keysym::BackSpace | Keysym::Delete | Keysym::Left | Keysym::Right));
        if !once && st.rate.1 > 0 {
            st.repeat = Some((ev.clone(), Instant::now() + Duration::from_millis(st.rate.0)));
        }
        st.key(ev);
        self.effects();
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        if self.st.repeat.as_ref().is_some_and(|r| r.0.raw_code == ev.raw_code) {
            self.st.repeat = None;
        }
    }
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) {
        self.st.mods = m;
    }
    fn update_repeat_info(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, info: RepeatInfo) {
        self.st.rate = match info {
            RepeatInfo::Repeat { rate, delay } => (delay as u64, rate.get() as u64),
            RepeatInfo::Disable => (0, 0),
        };
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        let st = &mut self.st;
        let s = st.scale as f32;
        for ev in events {
            st.pos = (ev.position.0 as f32 * s, ev.position.1 as f32 * s);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => st.moved(),
                PointerEventKind::Leave { .. } => {
                    st.hover = None;
                    st.dirty = true;
                }
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    self.serial = serial;
                    st.press();
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => st.release(),
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.value120 != 0 {
                        vertical.value120 as f32 / 120.0 * 64.0 * st.k()
                    } else if vertical.discrete != 0 {
                        vertical.discrete as f32 * 64.0 * st.k()
                    } else {
                        vertical.absolute as f32 * s
                    };
                    if d != 0.0 && st.menu.is_none() {
                        st.scroll_by(d);
                    }
                }
                _ => {}
            }
        }
        if let Some(p) = &self.pointer {
            let _ = p.set_cursor(conn, self.st.icon);
        }
        self.effects();
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl DataDeviceHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64, _: &wl_surface::WlSurface) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
}

impl DataSourceHandler for App {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: String, pipe: WritePipe) {
        // Written off the loop: a big copy can outgrow the pipe.
        let data = self.clip.clone();
        std::thread::spawn(move || {
            let mut f = std::fs::File::from(OwnedFd::from(pipe));
            let _ = f.write_all(data.as_bytes());
        });
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, src: &WlDataSource) {
        if self.source.as_ref().is_some_and(|s| s.inner() == src) {
            self.source = None;
        }
        src.destroy();
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
