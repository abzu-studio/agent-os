//! `aoslive hook`: run by Claude Code on its hook events, with the event as
//! JSON on stdin. Reports what the session does to the running aoslive and,
//! for a permission request, waits for an answer from its card or the
//! companion app. Without aoslive, or once Claude Code decides another way,
//! it prints nothing and Claude Code asks as usual.

use crate::notify::{LIVE, LPATH};
use aosblue::dbus::{Arg, Bus, ERROR, SIGNAL};
use rustix::event::{PollFd, PollFlags, poll};
use serde_json::Value;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let v: Value = serde_json::from_reader(std::io::stdin().lock())?;
    let s = |k: &str| v[k].as_str().unwrap_or_default();
    let tool = s("tool_name");
    let (event, detail) = match s("hook_event_name") {
        "UserPromptSubmit" => ("prompt", String::new()),
        "PreToolUse" => ("tool", describe(tool, &v["tool_input"], false)),
        "Stop" => ("done", line(s("last_assistant_message"))),
        "SessionEnd" => ("end", String::new()),
        "Notification" => match s("notification_type") {
            // Its own card already shows a permission request.
            "permission_prompt" => return Ok(()),
            _ => ("wait", line(s("message"))),
        },
        "PermissionRequest" => ("ask", describe(tool, &v["tool_input"], true)),
        _ => return Ok(()),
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
            ],
        )?;
        return Ok(());
    }
    // Watch for the answer before asking, so it can't slip past, and for
    // aoslive leaving (then Claude Code asks as usual).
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
        ],
    )?;
    let r = bus.wait(ask)?;
    if r.kind == ERROR {
        return Ok(()); // no aoslive: Claude Code asks as usual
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
    let d = match tool {
        "Bash" if full => s("command").to_owned(),
        "Bash" if !s("description").is_empty() => s("description").to_owned(),
        "Bash" => s("command").to_owned(),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Editing {}", file("file_path")),
        "Write" => format!("Writing {}", file("file_path")),
        "Read" => format!("Reading {}", file("file_path")),
        "Grep" | "Glob" => format!("Searching {}", s("pattern")),
        "WebFetch" => format!("Reading {}", s("url")),
        "WebSearch" => format!("Searching the web: {}", s("query")),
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
}
