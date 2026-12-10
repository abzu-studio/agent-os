//! Tabs: one Claude Code session each. A project is a folder; its threads
//! are tabs, and one tab per project can be its coordinator, which starts,
//! messages and reads the other threads through tools aosclaude serves
//! itself (an SDK MCP server on the control channel).
//!
//! The active tab's state lives in `St`'s own fields, so all of the drawing
//! and input code works on one session. Switching swaps those fields with
//! the tab's slot; a background tab is swapped in just long enough to read
//! its output.

use cosmic_text::{Buffer, Edit, Editor, Metrics, Wrap};
use serde_json::{Value, json};

use crate::chat::{Chat, Item, Kind};
use crate::{St, lay, proto, sessions, ui};

pub struct Tab {
    pub uid: u32,
    /// The project's coordinator.
    pub coord: bool,
    /// Started by the coordinator: it hears when a turn ends.
    pub child: bool,
    /// Changed since it was last looked at.
    pub unread: bool,
    /// The coordinator session last saved for its folder.
    saved: String,
    chat: Chat,
    claude: Option<proto::Claude>,
    cwd: String,
    editor: Editor<'static>,
    images: Vec<(String, String)>,
    laid: Vec<Option<lay::Laid>>,
    item_y: Vec<f32>,
    scroll: f32,
    scroll_to: f32,
    follow: bool,
    total: f32,
    sel: Option<(ui::Pt, ui::Pt)>,
}

/// A tool call from a coordinator, run once no tab is swapped in.
pub struct Call {
    from: u32,
    id: Value,
    req: String,
    name: String,
    args: Value,
}

const PROMPT: &str = "You are the coordinator of this project: the user plans and delegates through you. \
Each independent piece of work goes to its own thread (a separate Claude Code session in this folder, shown as a tab): \
start one with mcp__aos__new_thread and a complete brief, since it sees nothing of this conversation. \
Check on threads with mcp__aos__list_threads and mcp__aos__read_thread, and send follow-ups with mcp__aos__message_thread. \
When a thread you started ends a turn you get a message beginning with [thread ...]: tell the user what matters. \
Answer quick questions yourself; do real work in threads. Keep replies short.";

fn tools() -> Value {
    let thread = json!({"type": "string", "description": "The thread's id, such as t3"});
    json!([
        {"name": "list_threads", "description": "List this project's threads: id, title and state.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "new_thread", "description": "Start a thread (a separate Claude Code session in this project's folder) on a first message. Returns its id.",
         "inputSchema": {"type": "object", "properties": {
            "title": {"type": "string", "description": "A short title for its tab"},
            "prompt": {"type": "string", "description": "The complete brief: the thread sees nothing else"}},
          "required": ["prompt"]}},
        {"name": "message_thread", "description": "Send a thread a message, as if the user typed it there.",
         "inputSchema": {"type": "object", "properties": {"thread": thread, "text": {"type": "string"}}, "required": ["thread", "text"]}},
        {"name": "read_thread", "description": "Read a thread's latest messages, its state and any approval it is waiting for.",
         "inputSchema": {"type": "object", "properties": {"thread": thread,
            "last": {"type": "integer", "description": "How many recent items (default 8)"}}, "required": ["thread"]}}
    ])
}

/// The coordinator's session per folder, so reopening it resumes.
fn coord_file() -> std::path::PathBuf {
    ui::state_dir().join("coordinators")
}

fn coord_session(cwd: &str) -> Option<String> {
    let s = std::fs::read_to_string(coord_file()).ok()?;
    s.lines().find_map(|l| l.split_once('\t').filter(|p| p.0 == cwd).map(|p| p.1.to_owned()))
}

fn save_coord(cwd: &str, id: &str) {
    let s = std::fs::read_to_string(coord_file()).unwrap_or_default();
    let mut out: String = s.lines().filter(|l| !l.starts_with(&format!("{cwd}\t"))).map(|l| format!("{l}\n")).collect();
    out += &format!("{cwd}\t{id}\n");
    let _ = std::fs::create_dir_all(ui::state_dir());
    let _ = std::fs::write(coord_file(), out);
}

macro_rules! swap_slot {
    ($st:expr, $t:expr, $($f:ident),*) => { $(std::mem::swap(&mut $st.$f, &mut $t.$f);)* };
}

impl St {
    pub fn blank_tab(&mut self, cwd: String) -> Tab {
        let mut editor = Editor::new(Buffer::new(&mut self.fonts.fs, Metrics::new(15.0, 24.0)));
        editor.with_buffer_mut(|b| b.set_wrap(Wrap::WordOrGlyph));
        self.next_uid += 1;
        Tab {
            uid: self.next_uid,
            coord: false,
            child: false,
            unread: false,
            saved: String::new(),
            chat: Chat::default(),
            claude: None,
            cwd,
            editor,
            images: Vec::new(),
            laid: Vec::new(),
            item_y: Vec::new(),
            scroll: 0.0,
            scroll_to: 0.0,
            follow: true,
            total: 0.0,
            sel: None,
        }
    }

    fn swap(&mut self, i: usize) {
        let t = &mut self.tabs[i];
        swap_slot!(self, t, chat, claude, cwd, editor, images, laid, item_y, scroll, scroll_to, follow, total, sel);
    }

    /// Bring tab `i` into the window.
    pub fn switch(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if i != self.cur {
            self.swap(self.cur);
            self.swap(i);
            self.cur = i;
        }
        self.tabs[i].unread = false;
        self.menu = None;
        self.hover = None;
        if self.claude.is_none() {
            self.spawn();
        }
        let name = self.cwd.rsplit('/').next().unwrap_or("");
        self.title = Some(format!("Claude · {name}"));
        self.dirty = true;
    }

    /// Run `f` with tab `i` swapped in, then put things back.
    /// Inside, `cur` is `i`, so every tab still reads right.
    fn on<R>(&mut self, i: usize, f: impl FnOnce(&mut St) -> R) -> R {
        let a = self.cur;
        if i == a {
            return f(self);
        }
        self.swap(a);
        self.swap(i);
        self.cur = i;
        let focused = std::mem::replace(&mut self.focused, false);
        let r = f(self);
        self.focused = focused;
        self.cur = a;
        self.swap(i);
        self.swap(a);
        r
    }

    /// A new tab in `cwd`, resuming `id`, shown at once or not.
    pub fn open(&mut self, cwd: String, id: Option<&str>, coord: bool, show: bool) -> usize {
        let mut t = self.blank_tab(cwd);
        t.coord = coord;
        // A new thread keeps the model and effort picked in this window.
        t.chat.meta.model = self.chat.meta.model.clone();
        t.chat.meta.effort = self.chat.meta.effort.clone();
        self.tabs.push(t);
        let i = self.tabs.len() - 1;
        // Claude Code starts when the tab is shown or sent to, not before.
        if let Some(id) = id {
            self.on(i, |st| {
                sessions::load(&st.cwd, id, &mut st.chat);
                st.chat.meta.session = id.into();
            });
        }
        if show {
            self.switch(i);
        }
        i
    }

    /// Keep the open tabs for next time.
    pub fn save_tabs(&self) {
        let out: String = (0..self.tabs.len())
            .filter_map(|i| {
                let (t, s) = (&self.tabs[i], &self.tab_chat(i).meta.session);
                (!s.is_empty()).then(|| format!("{}\t{s}\t{}\t{}\t{}\n", self.tab_cwd(i), t.coord as u8, t.child as u8, (i == self.cur) as u8))
            })
            .collect();
        let _ = std::fs::create_dir_all(ui::state_dir());
        let _ = std::fs::write(ui::state_dir().join("tabs"), out);
    }

    /// Reopen the tabs saved last time; false if there were none.
    pub fn restore(&mut self) -> bool {
        let saved = std::fs::read_to_string(ui::state_dir().join("tabs")).unwrap_or_default();
        let mut show = None;
        for l in saved.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 5 || !std::path::Path::new(f[0]).is_dir() {
                continue;
            }
            let i = self.open(f[0].into(), Some(f[1]), f[2] == "1", false);
            self.tabs[i].child = f[3] == "1";
            if f[4] == "1" || show.is_none() {
                show = Some(i);
            }
        }
        let Some(i) = show else { return false };
        self.switch(i);
        self.close(0);
        true
    }

    /// Open this project's coordinator, or bring it forward.
    pub fn coordinator(&mut self) {
        let cwd = self.cwd.clone();
        if let Some(i) = self.tab_where(|t, c| t.coord && c == cwd) {
            return self.switch(i);
        }
        let id = coord_session(&cwd);
        let i = self.open(cwd, id.as_deref(), true, true);
        if self.chat.items.is_empty() {
            self.chat.note(Kind::Note, "The coordinator plans with you and runs the work in threads. Tell it what you want done.");
        }
        self.tabs[i].unread = false;
    }

    /// The first tab that `f` (tab, its folder) accepts.
    pub fn tab_where(&self, f: impl Fn(&Tab, &str) -> bool) -> Option<usize> {
        (0..self.tabs.len()).find(|&i| f(&self.tabs[i], self.tab_cwd(i)))
    }

    pub fn tab_cwd(&self, i: usize) -> &str {
        if i == self.cur { &self.cwd } else { &self.tabs[i].cwd }
    }

    pub fn tab_chat(&self, i: usize) -> &Chat {
        if i == self.cur { &self.chat } else { &self.tabs[i].chat }
    }

    /// The tabs of the active project, coordinator first.
    pub fn project_tabs(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tab_cwd(i) == self.cwd).collect();
        v.sort_by_key(|&i| !self.tabs[i].coord);
        v
    }

    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            return self.start(None);
        }
        if i == self.cur {
            let same = self.project_tabs().into_iter().rfind(|&j| j != i);
            self.switch(same.unwrap_or(if i == 0 { 1 } else { i - 1 }));
        }
        self.tabs.remove(i);
        if i < self.cur {
            self.cur -= 1;
        }
        self.dirty = true;
    }

    /// Every running session's output pipes, with the tab they belong to.
    pub fn pipes(&self) -> Vec<(usize, &proto::Claude)> {
        (0..self.tabs.len())
            .filter_map(|i| if i == self.cur { self.claude.as_ref() } else { self.tabs[i].claude.as_ref() }.map(|c| (i, c)))
            .collect()
    }

    /// Read tab `i`'s output; then run what coordinators asked for.
    pub fn read_tab(&mut self, i: usize) {
        let busy = self.tab_chat(i).busy;
        let n = self.tab_chat(i).items.len();
        self.on(i, |st| st.read_claude());
        let ch = self.tab_chat(i);
        let (grew, ended, session) = (ch.items.len() != n, busy && !ch.busy, ch.meta.session.clone());
        let t = &mut self.tabs[i];
        t.unread |= grew && i != self.cur;
        // A coordinator remembers its session for next time.
        if t.coord && !session.is_empty() && t.saved != session {
            t.saved = session.clone();
            save_coord(self.tab_cwd(i), &session);
        }
        if self.tabs[i].child && ended {
            self.report(i);
        }
        while !self.calls.is_empty() {
            let c = self.calls.remove(0);
            self.call(c);
        }
    }

    /// Tell the coordinator that one of its threads ended a turn.
    fn report(&mut self, i: usize) {
        let cwd = self.tab_cwd(i).to_owned();
        let Some(co) = self.tab_where(|t, c| t.coord && c == cwd) else { return };
        let ch = self.tab_chat(i);
        let last = ch.items.iter().rev().find(|it| matches!(it.kind, Kind::Text | Kind::Error)).map_or("", |it| it.text.as_str());
        let msg = format!("[thread t{} · {}] ended its turn{}:\n{}", self.tabs[i].uid, title(ch), state(ch), clip(last, 3000));
        self.send_to(co, msg);
    }

    /// A user message to tab `i`, as if typed there.
    fn send_to(&mut self, i: usize, text: String) {
        self.on(i, |st| st.send(text, Vec::new()));
        if i != self.cur {
            self.tabs[i].unread = true;
        }
    }

    /// An `mcp_message` from tab `from`'s CLI for our server.
    pub fn mcp(&mut self, from: u32, v: &Value) {
        let req = v["request_id"].as_str().unwrap_or("").to_owned();
        let m = &v["request"]["message"];
        let method = m["method"].as_str().unwrap_or("");
        let result = match method {
            "initialize" => json!({
                "protocolVersion": m["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "aosclaude", "version": env!("CARGO_PKG_VERSION")}
            }),
            "tools/list" => json!({"tools": tools()}),
            "tools/call" => {
                return self.calls.push(Call {
                    from,
                    id: m["id"].clone(),
                    req,
                    name: m["params"]["name"].as_str().unwrap_or("").into(),
                    args: m["params"]["arguments"].clone(),
                });
            }
            _ => json!({}),
        };
        // Notifications too want an answer, or the CLI drops the server.
        let id = if m["id"].is_null() { json!(0) } else { m["id"].clone() };
        self.mcp_reply(from, &req, &id, result);
    }

    fn mcp_reply(&mut self, from: u32, req: &str, id: &Value, result: Value) {
        let Some(i) = self.tabs.iter().position(|t| t.uid == from) else { return };
        let line = json!({"type": "control_response", "response": {"subtype": "success", "request_id": req,
            "response": {"mcp_response": {"jsonrpc": "2.0", "id": id, "result": result}}}});
        let c = if i == self.cur { self.claude.as_mut() } else { self.tabs[i].claude.as_mut() };
        if let Some(c) = c {
            c.send(&line.to_string());
        }
    }

    fn call(&mut self, c: Call) {
        let Some(co) = self.tabs.iter().position(|t| t.uid == c.from) else { return };
        let cwd = self.tab_cwd(co).to_owned();
        let thread = |st: &St| {
            let id = c.args["thread"].as_str().unwrap_or("").trim_start_matches('t');
            let uid: u32 = id.parse().ok()?;
            st.tabs.iter().position(|t| t.uid == uid && !t.coord)
        };
        let text = match c.name.as_str() {
            "list_threads" => {
                let v: Vec<String> = (0..self.tabs.len())
                    .filter(|&i| !self.tabs[i].coord && self.tab_cwd(i) == cwd)
                    .map(|i| {
                        let ch = self.tab_chat(i);
                        let who = if self.tabs[i].child { "yours" } else { "the user's" };
                        format!("t{} · {} · {} · {who}", self.tabs[i].uid, title(ch), state(ch).trim_start_matches(", "))
                    })
                    .collect();
                if v.is_empty() { "No threads yet.".into() } else { v.join("\n") }
            }
            "new_thread" => {
                let prompt = c.args["prompt"].as_str().unwrap_or("").to_owned();
                if prompt.trim().is_empty() {
                    "A thread needs a prompt.".into()
                } else {
                    let i = self.open(cwd, None, false, false);
                    self.tabs[i].child = true;
                    if let Some(t) = c.args["title"].as_str().filter(|t| !t.is_empty()) {
                        self.on(i, |st| st.chat.meta.title = t.into());
                    }
                    self.send_to(i, prompt);
                    format!("Started thread t{}. You'll get a [thread t{0}] message when it ends a turn.", self.tabs[i].uid)
                }
            }
            "message_thread" => match thread(self) {
                Some(i) => {
                    self.send_to(i, c.args["text"].as_str().unwrap_or("").into());
                    format!("Sent to t{}.", self.tabs[i].uid)
                }
                None => "No such thread; see list_threads.".into(),
            },
            "read_thread" => match thread(self) {
                Some(i) => {
                    let n = c.args["last"].as_u64().unwrap_or(8) as usize;
                    read(self.tab_chat(i), n)
                }
                None => "No such thread; see list_threads.".into(),
            },
            _ => format!("Unknown tool {}", c.name),
        };
        self.mcp_reply(c.from, &c.req, &c.id, json!({"content": [{"type": "text", "text": text}]}));
        self.dirty = true;
    }

    /// Sample tabs for `--preview`: a busy coordinator and a waiting thread.
    pub fn preview_tabs(&mut self) {
        self.tabs[self.cur].child = true;
        for (coord, title) in [(true, ""), (false, "Fix the bar's clock drift")] {
            let mut t = self.blank_tab(self.cwd.clone());
            t.coord = coord;
            t.chat.meta.title = title.into();
            t.chat.busy = coord;
            t.unread = !coord;
            self.tabs.insert(0, t);
            self.cur += 1;
        }
    }

    /// The extra CLI arguments of tab `cur`'s session.
    pub fn spawn_args(&self) -> Vec<String> {
        if !self.tabs[self.cur].coord {
            return Vec::new();
        }
        let cfg = json!({"mcpServers": {"aos": {"type": "sdk", "name": "aos"}}});
        ["--mcp-config", &cfg.to_string(), "--append-system-prompt", PROMPT]
            .map(str::to_owned)
            .to_vec()
    }
}

pub fn title(ch: &Chat) -> &str {
    if ch.meta.title.is_empty() { "New thread" } else { &ch.meta.title }
}

fn state(ch: &Chat) -> String {
    if let Some(a) = ch.asks.first() {
        format!(", waiting for the user to approve {}", a.tool)
    } else if ch.busy {
        ", working".into()
    } else {
        String::new()
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.into();
    }
    let mut e = n;
    while !s.is_char_boundary(e) {
        e -= 1;
    }
    format!("{}…", &s[..e])
}

/// A thread's recent conversation as text for the coordinator.
fn read(ch: &Chat, n: usize) -> String {
    let mut out = format!("{}{}\n", title(ch), state(ch));
    let items: Vec<&Item> = ch.items.iter().filter(|it| it.kind != Kind::Thinking && it.kind != Kind::Done).collect();
    for it in &items[items.len().saturating_sub(n.max(1))..] {
        let line = match (&it.kind, &it.tool) {
            (Kind::Tool, Some(t)) => format!("tool {} {}", t.name, crate::chat::summary(&t.name, &t.input)),
            (Kind::User, _) => format!("user: {}", clip(&it.text, 1500)),
            (Kind::Error, _) => format!("error: {}", clip(&it.text, 1500)),
            _ => clip(&it.text, 2500),
        };
        out += &format!("\n{line}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_stay_apart() {
        let mut st = St::new("/tmp".into());
        st.chat.meta.title = "active".into();
        let a = st.open("/tmp".into(), None, false, false);
        let b = st.open("/tmp".into(), None, true, false);
        st.on(a, |s| s.chat.meta.title = "A".into());
        assert_eq!(st.chat.meta.title, "active");
        assert_eq!(title(st.tab_chat(a)), "A");
        assert_eq!(st.project_tabs()[0], b);
        assert_eq!(read(st.tab_chat(a), 8).lines().next(), Some("A"));
        let from = st.tabs[b].uid;
        st.call(Call { from, id: json!(1), req: "r".into(), name: "read_thread".into(), args: json!({"thread": "t99"}) });
        st.close(a);
        assert_eq!(st.tabs.len(), 2);
        assert_eq!(st.chat.meta.title, "active");
    }
}
