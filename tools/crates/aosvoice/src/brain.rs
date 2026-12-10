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
matching the moment and the user's tone; let punctuation carry feeling (commas for pauses, ! when it fits).";

pub enum Event {
    /// A tool call starting: a short label for the screen.
    Act(String),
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
    PathBuf::from(rt).join("aosvoice.session")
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
            PROMPT,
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
        if let Some(id) = v["session_id"].as_str() {
            let _ = std::fs::write(last(), id);
        }
        Some(match v["type"].as_str() {
            Some("assistant") => v["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| c["type"] == "tool_use")
                .map(|c| Event::Act(label(c["name"].as_str().unwrap_or(""), &c["input"])))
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
    let args: Vec<String> = input
        .as_object()
        .into_iter()
        .flatten()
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
