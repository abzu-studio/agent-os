//! macOS: your AI agent, opened in Terminal about a file (a capture the app
//! saved), with the question as its first prompt.

use std::io;
use std::path::Path;
use std::process::Command;

pub fn ask(file: &str, q: &str) -> io::Result<()> {
    let a = aosagent::active()
        .filter(|a| a.installed())
        .ok_or_else(|| io::Error::other("no AI agent installed"))?;
    let q = if q.trim().is_empty() {
        "What's in this screenshot?"
    } else {
        q.trim()
    };
    let dir = Path::new(file).parent().unwrap_or(Path::new("."));
    // One shell line for Terminal: cd to the file's folder, then the agent.
    let sh = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    let mut line = format!("cd {}", sh(&dir.to_string_lossy()));
    for w in a.command(Some(&format!("{q} {file}"))) {
        line += " ";
        line += &sh(&w);
    }
    let apple = line.replace('\\', r"\\").replace('"', "\\\"");
    let ok = Command::new("osascript")
        .args([
            "-e",
            &format!("tell application \"Terminal\" to do script \"{apple}\""),
        ])
        .args(["-e", "tell application \"Terminal\" to activate"])
        .status()?
        .success();
    ok.then_some(())
        .ok_or_else(|| io::Error::other("Terminal did not open"))
}
