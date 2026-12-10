//! Backups, module `backup`: `scripts/backup` does the work (restic, on a
//! timer); this reads its state in `~/.config/agent-os/backup.*` and asks for
//! a run or the setup.

use std::{fs, io, process::Command};

pub struct Status {
    /// A destination is set (`~/.config/agent-os/backup.env`).
    pub set: bool,
    /// When the last backup finished, seconds since the epoch; 0 for never.
    pub last: u64,
    /// "run", "ok", "fail" or "" (none yet), and why it failed.
    pub state: String,
    pub why: String,
}

pub fn status() -> Status {
    let f = |ext| crate::aos().join(format!("backup.{ext}"));
    let line = fs::read_to_string(f("state")).unwrap_or_default();
    let mut w = line.trim().splitn(3, ' ');
    let state = w.next().unwrap_or_default().to_owned();
    let why = w.nth(1).unwrap_or_default().to_owned();
    Status {
        set: f("env").is_file(),
        last: fs::read_to_string(f("ok"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0),
        state,
        why,
    }
}

fn script() -> std::path::PathBuf {
    crate::repo().join("scripts/backup")
}

/// Back up now: the service runs it at idle priority and outlives the front end.
pub fn now() -> io::Result<()> {
    Command::new(script()).arg("now").status().map(drop)
}

/// Set the destination and password: asked in a terminal on the desktop, never
/// typed into Settings or the companion app.
pub fn setup() -> io::Result<()> {
    crate::exec(&format!(
        "kitty --hold {} init",
        crate::sh(&script().to_string_lossy())
    ))
}

/// "3 h ago" for `last`, `now` being seconds since the epoch.
pub fn ago(last: u64, now: u64) -> String {
    match now.saturating_sub(last) {
        _ if last == 0 => "never".into(),
        s if s < 90 => "just now".into(),
        s if s < 5400 => format!("{} min ago", s / 60),
        s if s < 129_600 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ago() {
        assert_eq!(super::ago(0, 100), "never");
        assert_eq!(super::ago(1000, 1030), "just now");
        assert_eq!(super::ago(1000, 1000 + 600), "10 min ago");
        assert_eq!(super::ago(1000, 1000 + 3 * 3600), "3 h ago");
        assert_eq!(super::ago(1000, 1000 + 3 * 86_400), "3 days ago");
    }
}
