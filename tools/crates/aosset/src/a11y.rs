//! Accessibility, module `a11y`: `scripts/a11y` keeps the settings in
//! `~/.config/agent-os/a11y` and hands them to GTK apps, Hyprland and the screen
//! reader; every kit tool reads the file itself ([`aoskit::a11y`]). This reads it
//! and asks the script for changes.

use std::{io, process::Command};

pub use aoskit::a11y::{A11y, TEXT};

/// The text sizes, as the chips show them ([`TEXT`]).
pub const TEXTS: [&str; 5] = ["100%", "125%", "150%", "175%", "200%"];

/// The switches, in the order Settings shows them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opt {
    Contrast,
    Still,
    Safe,
    Reader,
}

pub const OPTS: [Opt; 4] = [Opt::Contrast, Opt::Still, Opt::Safe, Opt::Reader];

impl Opt {
    /// The file's key, and `scripts/a11y set`'s.
    pub fn key(self) -> &'static str {
        match self {
            Opt::Contrast => "contrast",
            Opt::Still => "still",
            Opt::Safe => "safe",
            Opt::Reader => "reader",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Opt::Contrast => "High contrast",
            Opt::Still => "Reduce motion",
            Opt::Safe => "Colour-blind safe colours",
            Opt::Reader => "Screen reader",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Opt::Contrast => "Black and white surfaces; every colour at 7:1 or more.",
            Opt::Still => "No sliding, springing or moving traces, here and in apps.",
            Opt::Safe => "Blue-green for good, vermillion for bad, apart for every eye.",
            Opt::Reader => "Orca reads apps aloud. Super+Alt+S turns it on or off.",
        }
    }
    pub fn on(self, a: &A11y) -> bool {
        match self {
            Opt::Contrast => a.contrast,
            Opt::Still => a.still,
            Opt::Safe => a.safe,
            Opt::Reader => a.reader,
        }
    }
}

/// The text size's index into [`TEXT`].
pub fn text(a: &A11y) -> usize {
    TEXT.iter()
        .position(|t| (t - a.text).abs() < 0.01)
        .unwrap_or(0)
}

fn a11y(args: &[&str]) -> io::Result<()> {
    let o = Command::new(crate::repo().join("scripts/a11y"))
        .args(args)
        .output()?;
    if o.status.success() {
        return Ok(());
    }
    let e = String::from_utf8_lossy(&o.stderr);
    Err(io::Error::other(
        e.trim().trim_start_matches("a11y: ").to_owned(),
    ))
}

pub fn set_text(i: usize) -> io::Result<()> {
    TEXT.get(i)
        .map_or(Ok(()), |t| a11y(&["set", "text", &t.to_string()]))
}

pub fn set(o: Opt, on: bool) -> io::Result<()> {
    a11y(&["set", o.key(), if on { "1" } else { "0" }])
}
