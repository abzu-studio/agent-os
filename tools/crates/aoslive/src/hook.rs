//! `aoslive hook <agent>`: run by an AI agent on its hook events, with the
//! event as JSON on stdin (each agent module installs its hooks: Claude Code,
//! Codex, Gemini CLI). Reports what the session does to the running aoslive
//! and, for a permission request, waits for an answer from its card or the
//! companion app. Without aoslive, or once the agent decides another way, it
//! prints nothing and the agent asks as usual.

use crate::notify::{LIVE, LPATH};
use aosblue::dbus::{Arg, Bus, ERROR, SIGNAL};
use rustix::event::{PollFd, PollFlags, poll};
use serde_json::Value;

pub fn run(agent: &str) -> Result<(), Box<dyn std::error::Error>> {
    let v: Value = serde_json::from_reader(std::io::stdin().lock())?;
    let s = |k: &str| v[k].as_str().unwrap_or_default();
    let tool = s("tool_name");
    let Some((event, detail)) = event(&v) else {
        return Ok(());
    };
    let mut bus = Bus::session()?;
    let (sid, cwd) = (s("session_id"), s("cwd"));
    if event != "ask" {
        bus.call(
            LIVE,
            LPATH,
            LIVE,
            "Agent",
            &[
                Arg::Str(sid),
                Arg::Str(cwd),
                Arg::Str(event),
                Arg::Str(&detail),
                Arg::Str(agent),
            ],
        )?;
        return Ok(());
    }
    // Watch for the answer before asking, so it can't slip past, and for
    // aoslive leaving (then the agent asks as usual).
    bus.watch(&format!("type='signal',interface='{LIVE}'"))?;
    bus.watch(&format!(
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{LIVE}'"
    ))?;
    let ask = bus.call(
        LIVE,
        LPATH,
        LIVE,
        "Ask",
        &[
            Arg::Str(sid),
            Arg::Str(cwd),
            Arg::Str(tool),
            Arg::Str(&detail),
            Arg::Str(agent),
        ],
    )?;
    let r = bus.wait(ask)?;
    if r.kind == ERROR {
        return Ok(()); // no aoslive: the agent asks as usual
    }
    let id = r.arg(0).int().unwrap_or(0);
    // Only aoslive itself settles it: the reply came from its unique bus name, and a
    // signal from anyone else on the session bus is ignored.
    let live = r.sender;
    loop {
        let mut fds = [PollFd::new(&bus, PollFlags::IN)];
        poll(&mut fds, None)?;
        for m in bus.read()? {
            // aoslive left, or the request was settled elsewhere: no answer.
            if m.member == "NameOwnerChanged" && m.sender == "org.freedesktop.DBus"
                || m.sender == live && m.member == "Settled" && m.arg(0).int() == Some(id)
            {
                return Ok(());
            }
            if m.kind == SIGNAL
                && m.sender == live
                && m.member == "Answered"
                && m.arg(0).int() == Some(id)
            {
                let allow = m.arg(1).bool() == Some(true);
                let mut d = serde_json::json!({ "behavior": if allow { "allow" } else { "deny" } });
                if !allow {
                    d["message"] = "Denied from the Agent OS desktop".into();
                }
                println!(
                    "{}",
                    serde_json::json!({ "hookSpecificOutput": {
                        "hookEventName": "PermissionRequest", "decision": d }})
                );
                return Ok(());
            }
        }
    }
}

/// An agent's hook event as one of aoslive's: prompt, tool, wait, done, end
/// or ask, and what it says. Claude Code and Codex share event names and
/// fields; Gemini CLI has its own (and no permission request to answer).
fn event(v: &Value) -> Option<(&'static str, String)> {
    let s = |k: &str| v[k].as_str().unwrap_or_default();
    let tool = s("tool_name");
    Some(match s("hook_event_name") {
        "UserPromptSubmit" | "BeforeAgent" => ("prompt", String::new()),
        "PreToolUse" | "BeforeTool" => ("tool", describe(tool, &v["tool_input"], false)),
        "Stop" => ("done", line(s("last_assistant_message"))),
        "AfterAgent" => ("done", line(s("prompt_response"))),
        "SessionEnd" => ("end", String::new()),
        "Notification" => match s("notification_type") {
            // Its own card already shows a permission request.
            "permission_prompt" => return None,
            _ => ("wait", line(s("message"))),
        },
        "PermissionRequest" => ("ask", describe(tool, &v["tool_input"], true)),
        _ => return None,
    })
}

/// The first line of `s`, kept short for a card.
fn line(s: &str) -> String {
    let l = s
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    l.chars().take(160).collect()
}

/// What a tool call does, in words: "Editing main.rs", "cargo build".
/// `full` keeps the whole command, for a permission request.
fn describe(tool: &str, i: &Value, full: bool) -> String {
    let s = |k: &str| i[k].as_str().unwrap_or_default();
    let file = |k: &str| s(k).rsplit('/').next().unwrap_or_default().to_owned();
    // Claude Code's and Codex's tool names, then Gemini CLI's.
    let d = match tool {
        "Bash" | "run_shell_command" if full => s("command").to_owned(),
        "Bash" | "run_shell_command" if !s("description").is_empty() => s("description").to_owned(),
        "Bash" | "run_shell_command" => s("command").to_owned(),
        "Edit" | "MultiEdit" | "NotebookEdit" | "replace" => {
            format!("Editing {}", file("file_path"))
        }
        "apply_patch" => "Editing files".into(),
        "Write" | "write_file" => format!("Writing {}", file("file_path")),
        "Read" | "read_file" => format!("Reading {}", file("file_path")),
        "Grep" | "Glob" | "glob" | "search_file_content" | "grep_search" => {
            format!("Searching {}", s("pattern"))
        }
        "WebFetch" | "web_fetch" => format!("Reading {}", s("url")),
        "WebSearch" | "google_web_search" => format!("Searching the web: {}", s("query")),
        "Agent" | "Task" => format!("Agent: {}", s("description")),
        t => match t.strip_prefix("mcp__").and_then(|t| t.split_once("__")) {
            Some((server, f)) => format!("{server}: {}", f.replace('_', " ")),
            None => t.to_owned(),
        },
    };
    if full { d } else { line(&d) }
}

#[test]
fn describes_tools() {
    let v = serde_json::json!({ "file_path": "/a/b/main.rs", "command": "ls\n-la" });
    assert_eq!(describe("Edit", &v, false), "Editing main.rs");
    assert_eq!(describe("Bash", &v, false), "ls");
    assert_eq!(describe("Bash", &v, true), "ls\n-la");
    assert_eq!(
        describe("mcp__github__get_issue", &v, false),
        "github: get issue"
    );
    assert_eq!(describe("replace", &v, false), "Editing main.rs");
}

#[test]
fn maps_events() {
    let e = |j: Value| event(&j);
    let ev = |n: &str| serde_json::json!({ "hook_event_name": n });
    assert_eq!(e(ev("UserPromptSubmit")), Some(("prompt", String::new())));
    assert_eq!(e(ev("BeforeAgent")), Some(("prompt", String::new())));
    let g = serde_json::json!({ "hook_event_name": "AfterAgent", "prompt_response": "\nAll done.\nMore" });
    assert_eq!(e(g), Some(("done", "All done.".into())));
    let t = serde_json::json!({ "hook_event_name": "BeforeTool", "tool_name": "run_shell_command",
        "tool_input": { "command": "ls" } });
    assert_eq!(e(t), Some(("tool", "ls".into())));
    let p = serde_json::json!({ "hook_event_name": "Notification", "notification_type": "permission_prompt" });
    assert_eq!(e(p), None);
    assert_eq!(e(ev("PreCompact")), None);
}
