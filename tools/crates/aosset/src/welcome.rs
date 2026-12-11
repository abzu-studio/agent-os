//! The first-run setup, module `welcome`: at the first login after a fresh
//! install, Settings opens as a guided walk through the choices a new machine
//! needs (`aosset welcome`), and the companion app shows the same walk as its
//! Setup tab, both over the same sections: Network, Agent, Modules, Theme,
//! Companion, Backups. Finishing or skipping it leaves `~/.config/agent-os/welcome-done`;
//! after that nothing of it runs (`dotfiles/hypr/welcome.lua` checks the file).

use std::path::PathBuf;

pub fn done() -> PathBuf {
    crate::aos().join("welcome-done")
}

/// The setup is waiting: its module is installed and it isn't finished.
pub fn open() -> bool {
    crate::host::applied().iter().any(|m| m == "welcome") && !done().exists()
}
