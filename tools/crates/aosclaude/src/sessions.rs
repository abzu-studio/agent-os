//! Past sessions, from Claude Code's own transcripts
//! (`~/.claude/projects/<folder>/<session>.jsonl`): no index of our own.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::chat::{Chat, content_text};

pub struct Session {
    pub id: String,
    pub title: String,
    pub when: SystemTime,
}

fn root() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".claude"))
        .join("projects")
}

/// Claude Code's folder name for a working directory.
fn dir(cwd: &str) -> PathBuf {
    let name: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    root().join(name)
}

/// Up to `n` bytes from the start (`tail` false) or the end of a file.
fn chunk(p: &Path, n: u64, tail: bool) -> String {
    let Ok(mut f) = std::fs::File::open(p) else {
        return String::new();
    };
    if tail {
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(n)));
    }
    let mut b = Vec::new();
    let _ = f.take(n).read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

fn lines(s: &str) -> impl Iterator<Item = Value> + '_ {
    s.lines().filter_map(|l| serde_json::from_str(l).ok())
}

/// What the session is about: its title, or the first thing typed.
fn title(p: &Path) -> String {
    for v in lines(&chunk(p, 65536, true)).collect::<Vec<_>>().into_iter().rev() {
        for k in ["customTitle", "aiTitle", "summary"] {
            if let Some(t) = v[k].as_str().filter(|t| !t.is_empty()) {
                return t.into();
            }
        }
    }
    for v in lines(&chunk(p, 262144, false)) {
        if v["type"] == "user" && v["isMeta"].as_bool() != Some(true) {
            let (t, _) = content_text(&v["message"]["content"]);
            let t = t.trim();
            if !t.is_empty() && !t.starts_with('<') {
                return t.lines().next().unwrap_or("").chars().take(90).collect();
            }
        }
    }
    String::new()
}

/// The folder's sessions, newest first.
pub fn list(cwd: &str) -> Vec<Session> {
    let Ok(rd) = std::fs::read_dir(dir(cwd)) else {
        return Vec::new();
    };
    let mut v: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter()
        .take(30)
        .filter_map(|(when, p)| {
            let title = title(&p);
            let id = p.file_stem()?.to_string_lossy().into_owned();
            (!title.is_empty()).then_some(Session { id, title, when })
        })
        .collect()
}

/// Folders Claude Code has worked in, most recent first.
pub fn folders() -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(root()) else {
        return Vec::new();
    };
    let mut v: Vec<(SystemTime, String)> = Vec::new();
    for d in rd.flatten() {
        let Some((when, newest)) = std::fs::read_dir(d.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .filter(|(_, p)| p.extension().is_some_and(|x| x == "jsonl"))
            .max_by_key(|x| x.0)
        else {
            continue;
        };
        let cwd = lines(&chunk(&newest, 32768, false))
            .find_map(|l| l["cwd"].as_str().map(str::to_owned));
        if let Some(c) = cwd.filter(|c| Path::new(c).is_dir()) {
            v.push((when, c));
        }
    }
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut out: Vec<String> = Vec::new();
    for (_, c) in v {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out.truncate(16);
    out
}

/// Replay a session's transcript into `chat`.
pub fn load(cwd: &str, id: &str, chat: &mut Chat) {
    let p = dir(cwd).join(format!("{id}.jsonl"));
    let s = std::fs::read_to_string(p).unwrap_or_default();
    for v in lines(&s) {
        chat.apply(&v, true);
    }
}

/// "5 min ago", "yesterday"…
pub fn ago(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map_or(0, |d| d.as_secs());
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        86400..172800 => "yesterday".into(),
        _ => format!("{} days ago", s / 86400),
    }
}
