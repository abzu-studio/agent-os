//! Power, module `power`: `scripts/power` writes the profile to the hardware
//! and keeps the choice in `~/.config/agent-os/power` ("balanced 30"); this
//! reads that file and asks the script for changes.

use std::{fs, io, process::Command};

/// The profiles, as `scripts/power` names them, and as Dial shows them.
pub const PROFILES: [&str; 3] = ["power-saver", "balanced", "performance"];
pub const NAMES: [&str; 3] = ["Power saver", "Balanced", "Performance"];
/// Sleep when idle: minutes (0 never), as the chips show them.
pub const SLEEP: [u16; 4] = [0, 15, 30, 60];
pub const SLEEPS: [&str; 4] = ["Never", "15 min", "30 min", "1 hour"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Power {
    /// Index into [`PROFILES`].
    pub profile: usize,
    /// Index into [`SLEEP`].
    pub sleep: usize,
    /// A game holds the performance profile until it exits (`scripts/gamemode`).
    pub game: bool,
}

/// The saved choice; the script's defaults (balanced, 30 min) when there is none.
pub fn load() -> Power {
    let s = fs::read_to_string(crate::aos().join("power")).unwrap_or_default();
    let mut w = s.split_whitespace();
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    Power {
        profile: w
            .next()
            .and_then(|p| PROFILES.iter().position(|x| *x == p))
            .unwrap_or(1),
        sleep: w
            .next()
            .and_then(|m| SLEEP.iter().position(|x| m.parse::<u16>() == Ok(*x)))
            .unwrap_or(2),
        game: std::path::Path::new(&rt).join("agent-os-game").exists(),
    }
}

fn power(args: &[&str]) -> io::Result<()> {
    let o = Command::new(crate::repo().join("scripts/power"))
        .args(args)
        .output()?;
    if o.status.success() {
        return Ok(());
    }
    let e = String::from_utf8_lossy(&o.stderr);
    Err(io::Error::other(
        e.trim().trim_start_matches("power: ").to_owned(),
    ))
}

pub fn set(profile: usize) -> io::Result<()> {
    PROFILES.get(profile).map_or(Ok(()), |p| power(&["set", p]))
}

pub fn sleep(i: usize) -> io::Result<()> {
    SLEEP
        .get(i)
        .map_or(Ok(()), |m| power(&["sleep", &m.to_string()]))
}

/// Sleep now: the lock screen comes up first (hypridle's before_sleep_cmd).
pub fn suspend() -> io::Result<()> {
    Command::new("systemctl").arg("suspend").spawn().map(drop)
}
