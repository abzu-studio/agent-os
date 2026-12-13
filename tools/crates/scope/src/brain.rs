//! Claude Code, headless: `claude -p` in stream-json both ways, with the
//! Agent OS MCP server (this binary's `mcp`). One process per voice session;
//! a session within ten minutes of the last one resumes its conversation.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, SystemTime};

const PROMPT: &str = "You are the voice of Agent OS, the user's Arch Linux desktop (Hyprland). \
The user speaks to you through push-to-talk; your reply is spoken aloud. \
Act with the aos tools straight away, without announcing it. \
Then answer in one short, natural sentence (two at most), no markdown, no lists, no emoji. \
Answer in the language the user spoke (English or Spanish). \
If the request is unclear or would lose data, ask one short question instead. \
Start every reply with its mood in brackets, one of [calm] [warm] [upbeat] [serious], \
matching the moment and the user's tone; let punctuation carry feeling (commas for pauses, ! when it fits). \
A picture can go with your answer, drawn on the user's screen as you speak: after the mood, still before your words, add \
[drawing|figure|caption|name=number,...], every part optional. Drawings: {NAMES}, \
or window NAME to light up that open window. \
E.g. [sun|22°|clear tonight] [clock 18:22|6:22 PM] [dial 0.4|40%|volume] [|3|windows open] [||this week|Mon=21,Tue=23] [window brave]. \
Pick what fits this answer; none for small talk. It is never read aloud.";

pub enum Event {
    /// The agent is producing: one piece of its output arrived.
    Pulse,
    /// A tool call starting: its id, tool name, input, and a short label for the screen.
    Act(String, String, Value, String),
    /// A tool call finished: its id and whether it worked.
    Done(String, bool),
    /// The turn's final answer, to speak.
    Say(String),
    Fail(String),
}

pub struct Brain {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
}

fn last() -> PathBuf {
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    PathBuf::from(rt).join("scope.session")
}

impl Brain {
    pub fn start(model: &str) -> std::io::Result<Brain> {
        let me = std::env::current_exe()?;
        let mcp =
            json!({ "mcpServers": { "aos": { "command": me, "args": ["mcp"] } } }).to_string();
        let mut c = Command::new("claude");
        c.args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
        ])
        .args([
            "--model",
            model,
            "--mcp-config",
            &mcp,
            "--strict-mcp-config",
        ])
        // Built-in tools limited to web search: the desktop is reached only through aos,
        // never a shell, and no fetched page sits next to the desktop tools.
        .args([
            "--tools",
            "WebSearch",
            "--allowedTools",
            "mcp__aos,WebSearch",
            "--append-system-prompt",
            &PROMPT.replace("{NAMES}", crate::glyph::NAMES),
        ]);
        let f = last();
        let fresh = f
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|d| d < Duration::from_secs(600));
        if let Some(id) = fresh.then(|| std::fs::read_to_string(&f).ok()).flatten() {
            c.args(["--resume", id.trim()]);
        }
        let mut child = c
            .env("ENABLE_TOOL_SEARCH", "false")
            .current_dir(std::env::var_os("HOME").unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (stdin, out) = (
            child.stdin.take().unwrap(),
            BufReader::new(child.stdout.take().unwrap()),
        );
        Ok(Brain { child, stdin, out })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.out.get_ref().as_fd()
    }

    /// More lines already buffered (poll won't report them).
    pub fn pending(&self) -> bool {
        !self.out.buffer().is_empty()
    }

    pub fn ask(&mut self, text: &str) -> std::io::Result<()> {
        let m = json!({ "type": "user", "message": { "role": "user", "content": text } });
        writeln!(self.stdin, "{m}")?;
        self.stdin.flush()
    }

    /// One line of output (call when the fd is readable). None at EOF.
    pub fn read(&mut self) -> Option<Vec<Event>> {
        let mut line = String::new();
        if self.out.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let v: Value = serde_json::from_str(&line).unwrap_or_default();
        // The session to resume, once a turn (not at every piece of output).
        if let (Some("result"), Some(id)) = (v["type"].as_str(), v["session_id"].as_str()) {
            let _ = std::fs::write(last(), id);
        }
        Some(match v["type"].as_str() {
            Some("stream_event") => vec![Event::Pulse],
            Some("assistant") => v["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| c["type"] == "tool_use")
                .map(|c| {
                    let name = c["name"].as_str().unwrap_or("");
                    let id = c["id"].as_str().unwrap_or("").to_string();
                    Event::Act(
                        id,
                        name.into(),
                        c["input"].clone(),
                        label(name, &c["input"]),
                    )
                })
                .collect(),
            Some("user") => v["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| c["type"] == "tool_result")
                .map(|c| {
                    Event::Done(
                        c["tool_use_id"].as_str().unwrap_or("").into(),
                        c["is_error"] != true,
                    )
                })
                .collect(),
            Some("result") if v["is_error"] == true || v["subtype"] != "success" => {
                vec![Event::Fail(
                    v["result"]
                        .as_str()
                        .unwrap_or("something went wrong")
                        .into(),
                )]
            }
            Some("result") => vec![Event::Say(v["result"].as_str().unwrap_or("").into())],
            _ => Vec::new(),
        })
    }
}

impl Drop for Brain {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// "mcp__aos__volume" {"device":"output","level":40} -> "volume · output 40"
fn label(name: &str, input: &Value) -> String {
    let n = name.rsplit("__").next().unwrap_or(name).replace('_', " ");
    // A search is its query; any other tool, all it was given.
    let args: Vec<String> = input
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| input["query"].is_null() || *k == "query")
        .filter_map(|(_, v)| match v {
            Value::String(s) => Some(s.chars().take(40).collect()),
            Value::Number(x) => Some(x.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        })
        .collect();
    if args.is_empty() {
        n
    } else {
        format!("{n} · {}", args.join(" "))
    }
}
