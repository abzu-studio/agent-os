//! `aosagent`: open your AI agent, or hand it a question, from anywhere on
//! the desktop (Super+A, the bar, the palette, a screenshot).

use aosagent::{Agent, active, all, conf, which};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "\
aosagent: your AI agent, whichever it is

  open                       open it: its desktop app, else a terminal
  ask [--dir DIR] PROMPT..   a terminal with it and a first prompt (in DIR, else ~)
  list                       known agents: id, label, installed, yours
  use ID                     make ID yours (~/.config/agent-os/agent)";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        Some("open") => mine().and_then(|a| open(a, None)),
        Some("ask") => {
            let mut dir = None;
            let mut words = Vec::new();
            while let Some(w) = args.next() {
                match w.as_str() {
                    "--dir" => dir = args.next(),
                    _ => words.push(w),
                }
            }
            mine().and_then(|a| ask(a, dir, &words.join(" ")))
        }
        Some("list") => {
            use std::io::Write;
            let (me, mut o) = (active().map(|a| &a.id), std::io::stdout().lock());
            for a in all() {
                let (i, y) = (a.installed(), me == Some(&a.id));
                // A closed pipe (`| head`) ends the list quietly.
                let r = writeln!(o, "{}\t{}\t{}\t{}", a.id, a.label, u8::from(i), u8::from(y));
                if r.is_err() {
                    break;
                }
            }
            Ok(())
        }
        Some("use") => match args.next() {
            Some(id) if all().iter().any(|a| a.id == id) => {
                std::fs::write(conf("agent"), format!("{id}\n")).map_err(|e| e.to_string())
            }
            id => Err(format!("unknown agent {id:?}; see aosagent list")),
        },
        _ => Err(USAGE.into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aosagent: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Your agent, if one is installed; else say how to get one.
fn mine() -> Result<&'static Agent, String> {
    match active() {
        Some(a) if a.installed() => Ok(a),
        _ => {
            let why = "Turn one on in Settings > Modules, or add yours to agents.txt";
            let _ = spawn(Command::new("notify-send").args(["No AI agent installed", why]));
            Err(why.into())
        }
    }
}

fn ask(a: &Agent, dir: Option<String>, q: &str) -> Result<(), String> {
    let cli = a.procs.first().and_then(|c| which(c)).is_some();
    if q.is_empty() || a.ask.is_none() || !cli {
        // It takes no prompt here: open it with the prompt on the clipboard.
        if !q.is_empty() {
            let _ = spawn(Command::new("wl-copy").arg(q));
        }
        return open(a, dir);
    }
    term(a.command(Some(q)), dir)
}

fn open(a: &Agent, dir: Option<String>) -> Result<(), String> {
    match a.app.as_deref().filter(|p| which(p).is_some()) {
        Some(app) if dir.is_none() => spawn(&mut Command::new(app)),
        _ => term(a.command(None), dir),
    }
}

/// `cmd` in the user's terminal ($TERMINAL, else kitty), in `dir` or ~.
fn term(cmd: Vec<String>, dir: Option<String>) -> Result<(), String> {
    let t = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
    let dir = dir
        .or_else(|| std::env::var("HOME").ok())
        .unwrap_or_default();
    spawn(Command::new(t).current_dir(dir).arg("-e").args(cmd))
}

fn spawn(c: &mut Command) -> Result<(), String> {
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| format!("{:?}: {e}", c.get_program()))
}
