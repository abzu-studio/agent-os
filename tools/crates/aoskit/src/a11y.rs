//! Accessibility, module `a11y`: `~/.config/agent-os/a11y`, written by `scripts/a11y`.
//! One setting a line, `key value`: `text 1.25` (text and controls that much larger),
//! `contrast 1` (black and white surfaces, every colour at 7:1 or more), `still 1`
//! (no motion: springs land at once, agent traces stand still), `safe 1` (colours a
//! colour-blind eye tells apart: blue-green for good, vermillion for bad), `reader 1`
//! (the screen reader runs). Without the file, the module off, everything is as designed.
//!
//! [`crate::theme::Theme::load`] reads it, so a tool that follows the theme
//! ([`crate::ThemeWatch`]) follows these too, at no cost of its own.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct A11y {
    /// Text and controls times this (1 to 2).
    pub text: f32,
    pub contrast: bool,
    /// Reduced motion.
    pub still: bool,
    /// Colour-blind safe colours.
    pub safe: bool,
    pub reader: bool,
}

impl Default for A11y {
    fn default() -> Self {
        A11y {
            text: 1.0,
            contrast: false,
            still: false,
            safe: false,
            reader: false,
        }
    }
}

/// The text sizes Settings offers.
pub const TEXT: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

impl A11y {
    pub fn parse(s: &str) -> Self {
        let mut a = A11y::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once(' ')) {
            let (v, on) = (v.trim(), v.trim() == "1");
            match k {
                "text" => a.text = v.parse().unwrap_or(1.0f32).clamp(1.0, 2.0),
                "contrast" => a.contrast = on,
                "still" => a.still = on,
                "safe" => a.safe = on,
                "reader" => a.reader = on,
                _ => {}
            }
        }
        a
    }

    /// Read the file, and keep it for [`text`] and [`still`].
    pub fn load() -> Self {
        let home = std::env::var_os("HOME").unwrap_or_default();
        let f = std::path::Path::new(&home).join(".config/agent-os/a11y");
        let a = A11y::parse(&std::fs::read_to_string(f).unwrap_or_default());
        TEXT_BITS.store(a.text.to_bits(), Relaxed);
        STILL.store(a.still, Relaxed);
        a
    }
}

static TEXT_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0
static STILL: AtomicBool = AtomicBool::new(false);

/// Text scale, as of the last theme load: multiply a tool's layout scale by it.
pub fn text() -> f32 {
    f32::from_bits(TEXT_BITS.load(Relaxed))
}

/// Reduced motion, as of the last theme load. [`crate::Spring`] lands at once;
/// a tool with motion of its own (an agent's trace) draws it still.
pub fn still() -> bool {
    STILL.load(Relaxed)
}

/// WCAG contrast ratio of two 0xRRGGBB colours (1 to 21).
pub fn ratio(a: u32, b: u32) -> f32 {
    let l = |c: u32| {
        let ch = |s: u32| {
            let v = ((c >> s) & 255) as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    };
    let (x, y) = (l(a), l(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `c` moved toward `ink` until it reads at `min`:1 on `paper`.
pub fn legible(c: u32, paper: u32, ink: u32, min: f32) -> u32 {
    (0..=10)
        .map(|i| crate::mix(c, ink, i as f32 / 10.0))
        .find(|&c| ratio(c, paper) >= min)
        .unwrap_or(ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let a = A11y::parse("text 1.5\ncontrast 1\nstill 0\nsafe 1\nbogus\n");
        assert_eq!(a.text, 1.5);
        assert!(a.contrast && a.safe && !a.still && !a.reader);
        assert_eq!(A11y::parse("text 9").text, 2.0);
        assert_eq!(A11y::parse(""), A11y::default());
    }

    #[test]
    fn contrast() {
        assert!((ratio(0, 0xffffff) - 21.0).abs() < 0.01);
        let c = legible(0x2b39c0, 0x000000, 0xffffff, 7.0);
        assert!(ratio(c, 0) >= 7.0);
    }
}
