//! The conversation: what Claude Code's stream-json output (and a session's
//! transcript file) says, folded into items the window draws.

use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    User,
    Text,
    Thinking,
    Tool,
    Note,
    Error,
    Done,
}

pub struct Tool {
    pub id: String,
    pub name: String,
    pub input: Value,
    /// The input as it streams in, until the whole message arrives.
    pub partial: String,
    pub result: Option<String>,
    pub error: bool,
    /// The edit as unified diff lines (" ", "-", "+" first), from the result.
    pub patch: Vec<String>,
    /// A subagent's tool calls, for a Task/Agent call.
    pub kids: Vec<String>,
}

pub struct Item {
    pub kind: Kind,
    pub text: String,
    /// The assistant message it came from, and its block index while streaming.
    pub msg: String,
    pub block: i64,
    pub live: bool,
    pub tool: Option<Tool>,
    pub open: bool,
    /// Show all of a long output.
    pub full: bool,
    pub images: usize,
    /// Bumped on every change: the layout cache keys on it.
    pub rev: u64,
}

impl Item {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Item {
            kind,
            text: text.into(),
            msg: String::new(),
            block: -1,
            live: false,
            tool: None,
            open: false,
            full: false,
            images: 0,
            rev: 0,
        }
    }
}

/// A question Claude Code is waiting on: a tool to allow, or AskUserQuestion.
pub struct Ask {
    pub id: String,
    pub tool: String,
    pub input: Value,
    pub suggestions: Value,
    pub reason: String,
    /// AskUserQuestion: the chosen options per question, and typed answers.
    pub picks: Vec<Vec<bool>>,
    pub other: Vec<String>,
    /// When it arrived: approvals are ignored until it has been seen.
    pub at: std::time::Instant,
}

pub struct Model {
    pub value: String,
    pub resolved: String,
    pub name: String,
    pub desc: String,
    pub auto: bool,
    pub efforts: Vec<String>,
}

#[derive(Default)]
pub struct Meta {
    pub session: String,
    pub title: String,
    pub model: String,
    pub models: Vec<Model>,
    pub effort: String,
    pub mode: String,
    pub commands: Vec<(String, String)>,
    pub mcp: Vec<(String, String)>,
    pub version: String,
    pub cost: f64,
    pub context: u64,
    pub window: u64,
    pub status: String,
}

impl Meta {
    /// The session's model can run in auto mode.
    pub fn auto_ok(&self) -> bool {
        crate::ui::model(self).is_some_and(|m| m.auto)
    }
}

#[derive(Default)]
pub struct Chat {
    pub items: Vec<Item>,
    pub asks: Vec<Ask>,
    pub meta: Meta,
    pub busy: bool,
    /// The streaming message's id.
    cur: String,
    rev: u64,
    /// Something happened the user may want to hear about while away.
    pub notify: Option<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The text of a tool result or message content: a string, or text blocks.
pub fn content_text(v: &Value) -> (String, usize) {
    match v {
        Value::String(t) => (t.clone(), 0),
        Value::Array(a) => {
            let mut out = String::new();
            let mut images = 0;
            for b in a {
                match s(b, "type") {
                    "text" => {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out += s(b, "text");
                    }
                    "image" => images += 1,
                    _ => {}
                }
            }
            (out, images)
        }
        _ => (String::new(), 0),
    }
}

impl Chat {
    pub fn push(&mut self, mut it: Item) -> usize {
        self.rev += 1;
        it.rev = self.rev;
        self.items.push(it);
        self.items.len() - 1
    }

    pub fn touch(&mut self, i: usize) {
        self.rev += 1;
        self.items[i].rev = self.rev;
    }

    pub fn note(&mut self, kind: Kind, text: impl Into<String>) {
        self.push(Item::new(kind, text));
    }

    fn tool_index(&self, id: &str) -> Option<usize> {
        self.items
            .iter()
            .rposition(|i| i.tool.as_ref().is_some_and(|t| t.id == id))
    }

    /// One line of Claude Code's output (or of a transcript, `replay`).
    pub fn apply(&mut self, v: &Value, replay: bool) {
        match s(v, "type") {
            "stream_event" if v["parent_tool_use_id"].is_null() => self.stream(&v["event"]),
            "assistant" => self.assistant(v, replay),
            "user" => self.user(v, replay),
            "system" => self.system(v),
            "result" => self.result(v),
            "autocompact_state" => {
                self.meta.window = v["value"]["effective_window"].as_u64().unwrap_or(0)
            }
            "summary" if replay => self.meta.title = s(v, "summary").into(),
            "custom-title" | "ai-title" if replay => {
                let t = [s(v, "customTitle"), s(v, "aiTitle"), s(v, "title")];
                if let Some(t) = t.into_iter().find(|t| !t.is_empty()) {
                    self.meta.title = t.into();
                }
            }
            "control_cancel_request" => {
                let id = s(v, "request_id");
                self.asks.retain(|a| a.id != id);
            }
            "control_request" if s(&v["request"], "subtype") == "can_use_tool" => {
                let r = &v["request"];
                let n = r["input"]["questions"].as_array().map_or(0, Vec::len);
                let picks = (0..n)
                    .map(|q| {
                        let o = r["input"]["questions"][q]["options"].as_array();
                        vec![false; o.map_or(0, Vec::len)]
                    })
                    .collect();
                self.asks.push(Ask {
                    id: s(v, "request_id").into(),
                    tool: s(r, "tool_name").into(),
                    input: r["input"].clone(),
                    suggestions: r["permission_suggestions"].clone(),
                    reason: s(r, "decision_reason").into(),
                    picks,
                    other: vec![String::new(); n],
                    at: std::time::Instant::now(),
                });
                let what = match s(r, "tool_name") {
                    "AskUserQuestion" => "Claude has a question".to_owned(),
                    "ExitPlanMode" => "Claude's plan is ready".to_owned(),
                    t => format!("Claude wants to use {t}"),
                };
                self.notify = Some(what);
            }
            _ => {}
        }
    }

    fn stream(&mut self, e: &Value) {
        match s(e, "type") {
            "message_start" => {
                self.cur = s(&e["message"], "id").into();
                self.usage(&e["message"]["usage"]);
            }
            "content_block_start" => {
                let b = &e["content_block"];
                let kind = match s(b, "type") {
                    "text" => Kind::Text,
                    "thinking" => Kind::Thinking,
                    "tool_use" | "server_tool_use" => Kind::Tool,
                    _ => return,
                };
                let mut it = Item::new(kind, s(b, "text"));
                it.msg = self.cur.clone();
                it.block = e["index"].as_i64().unwrap_or(0);
                it.live = true;
                if kind == Kind::Tool {
                    it.tool = Some(Tool {
                        id: s(b, "id").into(),
                        name: s(b, "name").into(),
                        input: Value::Null,
                        partial: String::new(),
                        result: None,
                        error: false,
                        patch: Vec::new(),
                        kids: Vec::new(),
                    });
                }
                self.push(it);
            }
            "content_block_delta" => {
                let ix = e["index"].as_i64().unwrap_or(0);
                let Some(i) = self
                    .items
                    .iter()
                    .rposition(|it| it.live && it.msg == self.cur && it.block == ix)
                else {
                    return;
                };
                let d = &e["delta"];
                let it = &mut self.items[i];
                match s(d, "type") {
                    "text_delta" => it.text += s(d, "text"),
                    "thinking_delta" => it.text += s(d, "thinking"),
                    "input_json_delta" => {
                        if let Some(t) = &mut it.tool {
                            t.partial += s(d, "partial_json");
                        }
                    }
                    _ => return,
                }
                self.touch(i);
            }
            "message_delta" => self.usage(&e["usage"]),
            _ => {}
        }
    }

    fn usage(&mut self, u: &Value) {
        let n = |k| u[k].as_u64().unwrap_or(0);
        let c = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        if c > 0 {
            self.meta.context = c + n("output_tokens");
        }
    }

    fn assistant(&mut self, v: &Value, replay: bool) {
        let m = &v["message"];
        let id = s(m, "id").to_owned();
        let parent = s(v, "parent_tool_use_id");
        let parent = if parent.is_empty() {
            // Transcripts mark a subagent's lines as a side chain instead.
            if v["isSidechain"].as_bool() == Some(true) {
                return;
            }
            None
        } else {
            Some(parent.to_owned())
        };
        if parent.is_none() && !replay {
            self.usage(&m["usage"]);
        }
        let Some(blocks) = m["content"].as_array() else {
            return;
        };
        for b in blocks {
            let kind = match s(b, "type") {
                "text" => Kind::Text,
                "thinking" => Kind::Thinking,
                "tool_use" | "server_tool_use" => Kind::Tool,
                _ => continue,
            };
            if let Some(p) = &parent {
                // A subagent's step: one line under its Task call.
                if kind == Kind::Tool
                    && let Some(i) = self.tool_index(p)
                {
                    let line = format!("{} {}", s(b, "name"), summary(s(b, "name"), &b["input"]));
                    if let Some(t) = &mut self.items[i].tool {
                        t.kids.push(line);
                    }
                    self.touch(i);
                }
                continue;
            }
            let text = if kind == Kind::Thinking {
                s(b, "thinking")
            } else {
                s(b, "text")
            };
            let found = if kind == Kind::Tool {
                self.tool_index(s(b, "id"))
            } else {
                self.items
                    .iter()
                    .position(|it| it.live && it.msg == id && it.kind == kind)
            };
            let i = match found {
                Some(i) => i,
                None => {
                    if kind != Kind::Tool && text.trim().is_empty() {
                        continue;
                    }
                    let mut it = Item::new(kind, "");
                    it.msg = id.clone();
                    self.push(it)
                }
            };
            let it = &mut self.items[i];
            it.live = false;
            if kind == Kind::Tool {
                let name = s(b, "name");
                let t = it.tool.get_or_insert_with(|| Tool {
                    id: s(b, "id").into(),
                    name: name.into(),
                    input: Value::Null,
                    partial: String::new(),
                    result: None,
                    error: false,
                    patch: Vec::new(),
                    kids: Vec::new(),
                });
                t.input = b["input"].clone();
                t.partial.clear();
                // Edits and plans are what you review: they start open.
                it.open = matches!(
                    name,
                    "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "ExitPlanMode" | "TodoWrite"
                );
            } else if !text.is_empty() {
                it.text = text.into();
            }
            self.touch(i);
        }
    }

    fn user(&mut self, v: &Value, replay: bool) {
        if v["isSidechain"].as_bool() == Some(true) {
            return;
        }
        let m = &v["message"];
        let structured = if v["tool_use_result"].is_null() {
            &v["toolUseResult"]
        } else {
            &v["tool_use_result"]
        };
        if let Some(a) = m["content"].as_array() {
            for b in a {
                if s(b, "type") != "tool_result" {
                    continue;
                }
                let Some(i) = self.tool_index(s(b, "tool_use_id")) else {
                    continue;
                };
                let (text, _) = content_text(&b["content"]);
                let it = &mut self.items[i];
                let t = it.tool.as_mut().unwrap();
                t.error = b["is_error"].as_bool() == Some(true);
                it.open |= t.error;
                t.result = Some(text);
                if let Some(h) = structured["structuredPatch"].as_array() {
                    t.patch = hunks(h);
                }
                self.touch(i);
            }
        }
        // Our own prompts are drawn when sent; a transcript replays them.
        if !replay || v["isMeta"].as_bool() == Some(true) {
            return;
        }
        let (text, images) = content_text(&m["content"]);
        let text = command(&text).unwrap_or(text);
        if text.trim().is_empty() && images == 0 {
            return;
        }
        if text.starts_with("<local-command-stdout>") {
            let t = text
                .trim_start_matches("<local-command-stdout>")
                .trim_end_matches("</local-command-stdout>");
            if !t.trim().is_empty() {
                self.note(Kind::Note, t.trim());
            }
            return;
        }
        if text.starts_with('<') && text.contains("</") {
            return; // a hook or system reminder, not something the user typed
        }
        let mut it = Item::new(Kind::User, text);
        it.images = images;
        self.push(it);
    }

    fn system(&mut self, v: &Value) {
        match s(v, "subtype") {
            "init" => {
                let m = &mut self.meta;
                m.session = s(v, "session_id").into();
                m.model = s(v, "model").into();
                m.mode = s(v, "permissionMode").into();
                m.version = s(v, "claude_code_version").into();
                m.mcp = v["mcp_servers"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| (s(x, "name").to_owned(), s(x, "status").to_owned()))
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "status" => {
                self.meta.status = s(v, "status").into();
                if let Some(m) = v["permissionMode"].as_str() {
                    self.meta.mode = m.into();
                }
            }
            "compact_boundary" => self.note(Kind::Note, "Conversation compacted"),
            "local_command" | "informational" | "api_error" | "api_retry" => {
                let t = [s(v, "content"), s(v, "message"), s(v, "error")];
                if let Some(t) = t.into_iter().find(|t| !t.is_empty()) {
                    let t = t
                        .trim_start_matches("<local-command-stdout>")
                        .trim_end_matches("</local-command-stdout>")
                        .trim();
                    let k = if s(v, "subtype").starts_with("api") {
                        Kind::Error
                    } else {
                        Kind::Note
                    };
                    self.note(k, t);
                }
            }
            _ => {}
        }
    }

    fn result(&mut self, v: &Value) {
        self.busy = false;
        self.meta.status.clear();
        for it in &mut self.items {
            it.live = false;
        }
        if let Some(c) = v["total_cost_usd"].as_f64() {
            self.meta.cost = c;
        }
        if let Some(w) = v["modelUsage"].as_object().and_then(|m| m.values().filter_map(|u| u["contextWindow"].as_u64()).max()) {
            self.meta.window = w;
        }
        let sub = s(v, "subtype");
        if v["is_error"].as_bool() == Some(true) && sub == "success" {
            self.note(Kind::Error, s(v, "result"));
        } else if sub.starts_with("error") && sub != "error_during_execution" {
            let why = v["errors"]
                .as_array()
                .and_then(|e| e.first())
                .and_then(Value::as_str)
                .unwrap_or(sub);
            self.note(Kind::Error, why);
        }
        let secs = v["duration_ms"].as_f64().unwrap_or(0.0) / 1000.0;
        let turns = v["num_turns"].as_u64().unwrap_or(0);
        let mut line = format!("{secs:.1}s");
        if turns > 1 {
            line += &format!(" · {turns} turns");
        }
        if sub == "error_during_execution" {
            line = "Interrupted".into();
        }
        self.note(Kind::Done, line);
        self.notify = Some("Claude finished".into());
    }

    /// Ask answered: drop it and return the control response line.
    pub fn answer(&mut self, i: usize, resp: Value) -> String {
        let a = self.asks.remove(i);
        json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": a.id, "response": resp}
        })
        .to_string()
    }
}

/// The diff lines of a structured patch.
fn hunks(h: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, x) in h.iter().enumerate() {
        if k > 0 {
            out.push("⋯".into());
        }
        out.extend(
            x["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
    }
    out
}

/// A slash command as a transcript stores it, back to what was typed.
fn command(t: &str) -> Option<String> {
    let tag = |n: &str| {
        let a = t.find(&format!("<{n}>"))? + n.len() + 2;
        let b = t[a..].find(&format!("</{n}>"))? + a;
        Some(t[a..b].trim().to_owned())
    };
    let name = tag("command-name")?;
    let args = tag("command-args").unwrap_or_default();
    Some(if args.is_empty() {
        name
    } else {
        format!("{name} {args}")
    })
}

/// What a tool call is about, in a few words: its file, command or query.
pub fn summary(name: &str, i: &Value) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let path = |k| {
        let p = s(i, k);
        match p.strip_prefix(&home) {
            Some(r) if !home.is_empty() => format!("~{r}"),
            _ => p.to_owned(),
        }
    };
    let first = |t: &str| t.lines().next().unwrap_or("").to_owned();
    match name {
        "Bash" => first(s(i, "command")),
        "Read" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            let p = path("file_path");
            if p.is_empty() { path("notebook_path") } else { p }
        }
        "Grep" | "Glob" => {
            let p = s(i, "path");
            if p.is_empty() {
                s(i, "pattern").into()
            } else {
                format!("{} in {}", s(i, "pattern"), path("path"))
            }
        }
        "WebFetch" => s(i, "url").into(),
        "WebSearch" => s(i, "query").into(),
        "Task" | "Agent" => s(i, "description").into(),
        "Skill" => s(i, "skill").into(),
        "TodoWrite" => "Update the to-do list".into(),
        "ExitPlanMode" => "Plan".into(),
        "AskUserQuestion" => "Question".into(),
        _ => {
            // The first short string argument says it best.
            i.as_object()
                .and_then(|o| o.values().find_map(Value::as_str))
                .map(first)
                .unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(c: &mut Chat, lines: &[Value]) {
        for l in lines {
            c.apply(l, false);
        }
    }

    #[test]
    fn stream_then_message() {
        let mut c = Chat::default();
        let ev = |e: Value| json!({"type": "stream_event", "event": e, "parent_tool_use_id": null});
        feed(&mut c, &[
            ev(json!({"type": "message_start", "message": {"id": "m1", "usage": {"input_tokens": 10}}})),
            ev(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
            ev(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Hel"}})),
            ev(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "lo"}})),
            ev(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t1", "name": "Edit"}})),
            ev(json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"file_path\":"}})),
        ]);
        assert_eq!(c.items.len(), 2);
        assert_eq!(c.items[0].text, "Hello");
        assert!(c.items[0].live);
        // The whole message, one block per line as Claude Code sends it.
        feed(&mut c, &[
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m1", "content": [{"type": "text", "text": "Hello"}]}}),
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m1", "content": [{"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "/x", "old_string": "a", "new_string": "b"}}]}}),
            json!({"type": "assistant", "parent_tool_use_id": "t1", "message": {"id": "m2", "content": [{"type": "tool_use", "id": "k1", "name": "Read", "input": {"file_path": "/y"}}]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "done"}]}, "tool_use_result": {"structuredPatch": [{"lines": ["-a", "+b"]}]}}),
            json!({"type": "result", "subtype": "success", "duration_ms": 1500, "num_turns": 2, "total_cost_usd": 0.01}),
        ]);
        assert_eq!(c.items.len(), 3);
        assert!(!c.items[0].live);
        let t = c.items[1].tool.as_ref().unwrap();
        assert_eq!(t.input["file_path"], "/x");
        assert_eq!(t.result.as_deref(), Some("done"));
        assert_eq!(t.patch, ["-a", "+b"]);
        assert_eq!(t.kids, ["Read /y"]);
        assert!(c.items[1].open);
        assert_eq!(c.items[2].kind, Kind::Done);
        assert!(!c.busy);
    }

    #[test]
    fn asks() {
        let mut c = Chat::default();
        c.apply(&json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": [{"question": "Q?", "options": [{"label": "A"}, {"label": "B"}]}]}}}), false);
        assert_eq!(c.asks[0].picks, [vec![false, false]]);
        c.apply(&json!({"type": "control_cancel_request", "request_id": "r1"}), false);
        assert!(c.asks.is_empty());
    }

    #[test]
    fn transcript() {
        let mut c = Chat::default();
        c.apply(&json!({"type": "user", "message": {"content": "<command-name>/compact</command-name>"}}), true);
        c.apply(&json!({"type": "user", "isMeta": true, "message": {"content": "meta"}}), true);
        c.apply(&json!({"type": "user", "message": {"content": [{"type": "text", "text": "hi"}, {"type": "image"}]}}), true);
        assert_eq!(c.items.len(), 2);
        assert_eq!(c.items[0].text, "/compact");
        assert_eq!(c.items[1].images, 1);
    }
}
