//! Night light: the screen's colours warmed by a colour transform that
//! Hyprland applies in hardware, held by `aosdisplay night` while it is on
//! (Hyprland drops the transform when its holder exits). The choice lives in
//! `~/.config/agent-os/night` as `<mode> <kelvin>`.

use std::fs;
use std::io;

/// Off, always on, or on while the theme is dark (its day/night schedule).
pub const MODES: [&str; 3] = ["Off", "On", "With dark mode"];
/// The same, as the file says them.
const KEYS: [&str; 3] = ["off", "on", "dark"];
/// The warmth range, warmest first.
pub const WARM: (u16, u16) = (2500, 6000);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Night {
    pub mode: usize,
    pub kelvin: u16,
}

pub fn load() -> Night {
    let s = fs::read_to_string(crate::aos().join("night")).unwrap_or_default();
    let mut w = s.split_whitespace();
    let mode = w
        .next()
        .and_then(|m| KEYS.iter().position(|k| *k == m))
        .unwrap_or(0);
    let kelvin = w
        .next()
        .and_then(|k| k.parse().ok())
        .unwrap_or(4000)
        .clamp(WARM.0, WARM.1);
    Night { mode, kelvin }
}

/// Save; a running holder sees the change (and exits when it is off).
pub fn save(n: Night) -> io::Result<()> {
    let dir = crate::aos();
    let tmp = dir.join(".night");
    fs::write(&tmp, format!("{} {}\n", KEYS[n.mode.min(2)], n.kelvin))?;
    // A rename, so the holder's watch on the folder sees it.
    fs::rename(tmp, dir.join("night"))
}

/// Start the holder through Hyprland, so it outlives the front end. One
/// already running keeps the transform; this one then exits.
pub fn start() -> io::Result<()> {
    let bin = crate::home().join(".local/bin/aosdisplay");
    crate::exec(&format!("{} night", crate::sh(&bin.to_string_lossy())))
}

/// The warmth to show now, if any; `light`: the theme is light.
pub fn wanted(n: Night, light: bool) -> Option<u16> {
    match n.mode {
        1 => Some(n.kelvin),
        2 if !light => Some(n.kelvin),
        _ => None,
    }
}

/// A colour temperature's red, green and blue gains (Tanner Helland's fit
/// of the Planckian locus), white = 1.
pub fn gains(kelvin: u16) -> [f64; 3] {
    let t = f64::from(kelvin) / 100.0;
    let r = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let g = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    [r, g, b].map(|c| (c / 255.0).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warmth() {
        let [r, g, b] = gains(6600);
        assert!(r == 1.0 && g > 0.99 && b == 1.0);
        let [r, g, b] = gains(3000);
        assert!(r == 1.0 && g < 0.75 && b < 0.45);
    }
}
