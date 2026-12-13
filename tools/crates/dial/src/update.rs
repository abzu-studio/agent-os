//! OS updates, module `updates`: `scripts/update` does the work (and the
//! daily check, on a timer); this reads its state in
//! `~/.config/agent-os/update.*` and asks for a check, an update or a rollback.

use std::{fs, io, path::Path, process::Command};

#[derive(Default)]
pub struct Status {
    /// check, avail, none, run, ok, reboot, fail, undone; "" before the first check.
    pub state: String,
    /// When the state was written, seconds since the epoch.
    pub when: u64,
    /// The update count (avail) or what happened.
    pub text: String,
    /// The newer Agent OS release, if any.
    pub release: String,
    /// Its tag is signed by the release key; scripts/update installs no other.
    pub signed: bool,
    /// Agent OS changes (PR titles) in it.
    pub os: Vec<String>,
    /// Package updates: name, from, to.
    pub pkgs: Vec<[String; 3]>,
    /// The last update can be rolled back.
    pub undo: bool,
}

pub fn status() -> Status {
    let f = |ext| crate::aos().join(format!("update.{ext}"));
    let line = fs::read_to_string(f("state")).unwrap_or_default();
    let mut w = line.trim().splitn(3, ' ');
    let mut s = Status {
        state: w.next().unwrap_or_default().into(),
        when: w.next().and_then(|t| t.parse().ok()).unwrap_or(0),
        text: w.next().unwrap_or_default().into(),
        undo: Path::new("/var/lib/agent-os/update.before").is_file(),
        ..Status::default()
    };
    for l in fs::read_to_string(f("changes")).unwrap_or_default().lines() {
        match l.split_once(' ') {
            Some(("release", t)) => {
                let (tag, how) = t.split_once(' ').unwrap_or((t, ""));
                s.release = tag.into();
                s.signed = how == "signed";
            }
            Some(("os", t)) => s.os.push(t.into()),
            Some(("pkg", t)) => {
                let mut p = t.split(' ').map(String::from);
                if let (Some(n), Some(a), Some(b)) = (p.next(), p.next(), p.next()) {
                    s.pkgs.push([n, a, b]);
                }
            }
            _ => {}
        }
    }
    s
}

impl Status {
    /// One line on where things stand; `now` in seconds since the epoch.
    pub fn summary(&self, now: u64) -> String {
        let ago = crate::backup::ago(self.when, now);
        match self.state.as_str() {
            "check" => "Looking for updates…".into(),
            "avail" => {
                let n = self.pkgs.len();
                let p = if n == 1 { "package" } else { "packages" };
                match (self.release.is_empty(), n) {
                    (false, _) if !self.signed => format!(
                        "Agent OS {} isn't signed by the release key, so it won't install.",
                        self.release
                    ),
                    (false, 0) => format!("Agent OS {} is ready to install.", self.release),
                    (false, _) => format!("Agent OS {} and {n} {p} are ready.", self.release),
                    _ => format!("{n} {p} can be updated."),
                }
            }
            "none" => format!("Up to date (checked {ago})."),
            "run" if self.text.is_empty() => "Updating…".into(),
            "run" => format!("{}…", cap(&self.text)),
            "reboot" => "Updated. Restart to finish.".into(),
            "ok" => format!("{} {ago}.", cap(&self.text)),
            "fail" => format!("The last try failed: {}", self.text),
            "undone" => format!("Rolled back {ago}: {}", self.text),
            _ => "Not checked yet.".into(),
        }
    }

    /// Something for the user to do or know: an update ready, a restart, a failure.
    pub fn notice(&self) -> bool {
        matches!(self.state.as_str(), "avail" | "reboot" | "fail" | "undone")
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn script() -> String {
    crate::sh(&crate::repo().join("scripts/update").to_string_lossy())
}

/// Look for updates; the state file says when it is done.
pub fn check() -> io::Result<()> {
    Command::new("setsid")
        .args([
            "-f",
            "sh",
            "-c",
            &format!("{} check >/dev/null 2>&1", script()),
        ])
        .status()
        .map(drop)
}

/// Update, or roll back: in a terminal on the desktop, where sudo can ask
/// for the password and every step shows.
pub fn run(rollback: bool) -> io::Result<()> {
    let arg = if rollback { " rollback" } else { "" };
    crate::exec(&format!("kitty --hold {}{arg}", script()))
}

pub fn restart() -> io::Result<()> {
    Command::new("systemctl").arg("reboot").status().map(drop)
}

#[cfg(test)]
mod tests {
    use super::Status;

    #[test]
    fn summary() {
        let s = |state: &str, release: &str, n: usize| Status {
            state: state.into(),
            release: release.into(),
            signed: true,
            pkgs: vec![Default::default(); n],
            when: 1000,
            text: "updated".into(),
            ..Status::default()
        };
        assert_eq!(
            s("avail", "v2026.12.17", 3).summary(1000),
            "Agent OS v2026.12.17 and 3 packages are ready."
        );
        assert_eq!(s("avail", "", 1).summary(1000), "1 package can be updated.");
        let unsigned = Status {
            signed: false,
            ..s("avail", "v2026.12.17", 0)
        };
        assert_eq!(
            unsigned.summary(1000),
            "Agent OS v2026.12.17 isn't signed by the release key, so it won't install."
        );
        assert_eq!(s("ok", "", 0).summary(1000 + 7200), "Updated 2 h ago.");
        assert_eq!(s("", "", 0).summary(0), "Not checked yet.");
        assert!(s("reboot", "", 0).notice() && !s("none", "", 0).notice());
    }
}
