//! The agent registry: every AI agent Agent OS knows (`dotfiles/agents.txt`,
//! plus the user's `~/.config/agent-os/agents.txt`), which one is the user's,
//! and the command that opens it. Agent-aware tools ask here instead of
//! naming an agent: Claude Code, Codex, Gemini CLI or one the user adds.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub id: String,
    /// What the desktop calls it: "Claude", "Codex".
    pub label: String,
    /// Executable names; the first is the command that runs it in a terminal.
    pub procs: Vec<String>,
    /// How it takes a first prompt: `Some("")` as the last argument, `Some(flag)`
    /// after a flag, `None` not at all.
    pub ask: Option<String>,
    /// A desktop app to open instead of the terminal.
    pub app: Option<String>,
    /// Arguments that make it answer one prompt and exit (the prompt follows),
    /// for tools that ask it things in the background; `None` if it can't.
    pub run: Option<Vec<String>>,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from)
}

/// `~/.config/agent-os/<f>`.
pub fn conf(f: &str) -> PathBuf {
    home().join(".config/agent-os").join(f)
}

/// Agents in the registry's format; a later line with the same id replaces an earlier one.
pub fn parse(text: &str, into: &mut Vec<Agent>) {
    for l in text.lines() {
        let l = l.split('#').next().unwrap_or_default();
        let f: Vec<&str> = l.split_whitespace().collect();
        // An older list also had a colour third (six hex digits); it is skipped.
        let hex = |c: &str| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit());
        let (id, label, procs, ask, app, run) = match f[..] {
            [id, label, c, procs, ask, app] if hex(c) => (id, label, procs, ask, app, "!"),
            [id, label, procs, ask, app, run] => (id, label, procs, ask, app, run),
            [id, label, procs, ask, app] => (id, label, procs, ask, app, "!"),
            _ => continue,
        };
        let a = Agent {
            id: id.into(),
            label: label.into(),
            procs: procs
                .split(',')
                .filter(|p| !p.is_empty())
                .map(Into::into)
                .collect(),
            ask: match ask {
                "!" => None,
                "-" => Some(String::new()),
                f => Some(f.into()),
            },
            app: (app != "-").then(|| app.into()),
            run: (run != "!").then(|| run.split(',').map(Into::into).collect()),
        };
        match into.iter_mut().find(|b| b.id == a.id) {
            Some(b) => *b = a,
            None => into.push(a),
        }
    }
}

/// The list this build came with, for a tool installed on its own (a
/// standalone release, a macOS app) with no Agent OS checkout to read.
const BUILT_IN: &str = include_str!("../../../../dotfiles/agents.txt");

/// Every agent: the repo's list (else the built-in one), then the user's.
/// Read once per process.
pub fn all() -> &'static [Agent] {
    static ALL: OnceLock<Vec<Agent>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = Vec::new();
        let read = |f| std::fs::read_to_string(conf(f));
        parse(
            &read("repo/dotfiles/agents.txt").unwrap_or_else(|_| BUILT_IN.into()),
            &mut v,
        );
        if let Ok(t) = read("agents.txt") {
            parse(&t, &mut v);
        }
        v
    })
}

/// Which agent a process is, by index into [`all`]: `exe` is the executable's
/// name (a 15-byte `comm` matches by prefix), `arg1` the first argument, the
/// script for a CLI run by node, bun, deno or python.
pub fn of(exe: &str, arg1: Option<&str>) -> Option<usize> {
    find(all(), exe, arg1)
}

pub fn find(all: &[Agent], exe: &str, arg1: Option<&str>) -> Option<usize> {
    let base = |s: &str| {
        let s = s.rsplit('/').next().unwrap_or(s);
        [".js", ".mjs", ".cjs", ".py"]
            .iter()
            .find_map(|x| s.strip_suffix(x))
            .unwrap_or(s)
            .to_owned()
    };
    let exe = base(exe);
    let is = |n: &str, p: &str| n == p || n.len() == 15 && p.starts_with(n);
    let script = matches!(
        exe.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'),
        "node" | "bun" | "deno" | "python"
    );
    let name = match arg1 {
        Some(a) if script => base(a),
        _ => exe,
    };
    all.iter()
        .position(|a| a.procs.iter().any(|p| is(&name, p)))
}

/// Is `cmd` on PATH (or in ~/.local/bin, which a login manager's PATH may
/// lack, or on macOS Homebrew's, which an app's PATH lacks)?
pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let brew: &[&str] = if cfg!(target_os = "macos") {
        &["/opt/homebrew/bin", "/usr/local/bin"]
    } else {
        &[]
    };
    std::env::split_paths(&path)
        .chain([home().join(".local/bin")])
        .chain(brew.iter().map(PathBuf::from))
        .map(|d| d.join(cmd))
        .find(|p| is_exec(p))
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Agent {
    pub fn installed(&self) -> bool {
        self.procs.first().and_then(|c| which(c)).is_some()
            || self.app.as_deref().and_then(which).is_some()
    }

    /// The command that answers `prompt` on stdout and exits, if it has one.
    pub fn headless(&self, prompt: &str) -> Option<Vec<String>> {
        let mut c = vec![self.procs.first()?.clone()];
        c.extend(self.run.clone()?);
        c.push(prompt.into());
        Some(c)
    }

    /// The terminal command for it, with a first prompt if it takes one.
    pub fn command(&self, prompt: Option<&str>) -> Vec<String> {
        let mut c: Vec<String> = self.procs.first().cloned().into_iter().collect();
        if let (Some(p), Some(f)) = (prompt, &self.ask) {
            if !f.is_empty() {
                c.push(f.clone());
            }
            c.push(p.into());
        }
        c
    }
}

/// The user's agent: the one named in `~/.config/agent-os/agent`, else the
/// first installed, else the first known.
pub fn active() -> Option<&'static Agent> {
    let all = all();
    let id = std::fs::read_to_string(conf("agent")).unwrap_or_default();
    all.iter()
        .find(|a| a.id == id.trim())
        .or_else(|| all.iter().find(|a| a.installed()))
        .or(all.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Vec<Agent> {
        let mut v = Vec::new();
        parse(BUILT_IN, &mut v);
        v
    }

    #[test]
    fn parses() {
        let v = reg();
        assert_eq!(v[0].id, "claude");
        assert_eq!(v[0].command(Some("hi")), ["claude", "hi"]);
        let g = v.iter().find(|a| a.id == "gemini").unwrap();
        assert_eq!(g.command(Some("hi")), ["gemini", "-i", "hi"]);
        let a = v.iter().find(|a| a.ask.is_none()).unwrap();
        assert_eq!(a.command(Some("hi")).len(), 1);
        let mut w = v.clone();
        parse("claude Mine claude - -\nnew New new - -\n", &mut w);
        assert_eq!((w[0].label.as_str(), w[0].app.as_deref()), ("Mine", None));
        assert_eq!(w.len(), v.len() + 1);
        parse("old Old d97757 old - -\n", &mut w);
        assert_eq!(w.last().unwrap().procs, ["old"]);
        assert_eq!(v[0].headless("hi").unwrap(), ["claude", "-p", "hi"]);
        let c = v.iter().find(|a| a.id == "codex").unwrap();
        assert_eq!(
            c.headless("hi").unwrap(),
            ["codex", "exec", "--skip-git-repo-check", "hi"]
        );
        assert!(w.last().unwrap().headless("hi").is_none());
    }

    #[test]
    fn finds() {
        let v = reg();
        let id = |e, a| find(&v, e, a).map(|i| v[i].id.as_str());
        assert_eq!(id("claude", None), Some("claude"));
        assert_eq!(id("/usr/bin/node", Some("/usr/bin/gemini")), Some("gemini"));
        assert_eq!(id("node", Some("/x/codex.js")), Some("codex"));
        assert_eq!(id("node", Some("server.js")), None);
        assert_eq!(id("bash", Some("claude")), None);
        assert_eq!(id("cursor-agent", None), Some("cursor-agent"));
        assert_eq!(id("python3.13", Some("/usr/bin/aider")), Some("aider"));
    }
}
