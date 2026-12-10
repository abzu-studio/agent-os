//! Session restore: Hyprland's config saves the open apps to
//! `~/.config/agent-os/session` and reopens them at login, unless
//! `session-off` is there (dotfiles/hypr/hyprland.lua).

use std::{fs, io};

fn off() -> std::path::PathBuf {
    crate::aos().join("session-off")
}

pub fn on() -> bool {
    !off().exists()
}

/// Apps the next login would reopen.
pub fn apps() -> usize {
    let s = fs::read_to_string(crate::aos().join("session")).unwrap_or_default();
    s.lines().filter(|l| !l.is_empty()).count()
}

pub fn set(on: bool) -> io::Result<()> {
    if on {
        fs::remove_file(off()).or_else(|e| match e.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(e),
        })
    } else {
        fs::write(off(), "")
    }
}
