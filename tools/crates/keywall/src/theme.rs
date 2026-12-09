//! Colours from the active theme, `~/.config/claude-os/theme/colors.toml`
//! (Omarchy's format: `key = "#rrggbb"`). Missing keys keep the defaults.

use crate::draw::Rgba;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub a1: u32,
    pub a2: u32,
    pub top: u32,
    pub bottom: u32,
    pub chip: u32,
    pub key: u32,
    pub text: u32,
    pub dim: u32,
    pub mods: u32,
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Theme {
            a1: 0x33ccff,
            a2: 0x00ff99,
            top: 0x0c1117,
            bottom: 0x05070a,
            chip: 0x121a23,
            key: 0x17222e,
            text: 0xe6edf3,
            dim: 0x8b98a5,
            mods: 0x9fb3c8,
        };
        let path = std::env::var_os("HOME").unwrap_or_default();
        let text = std::fs::read_to_string(std::path::Path::new(&path).join(".config/claude-os/theme/colors.toml"));
        for line in text.unwrap_or_default().lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let Ok(v) = u32::from_str_radix(v.trim().trim_matches('"').trim_start_matches('#'), 16) else {
                continue;
            };
            let slot = match k.trim() {
                "accent" => &mut t.a1,
                "green" => &mut t.a2,
                "dark_background" => &mut t.top,
                "darker_background" => &mut t.bottom,
                "background" => &mut t.chip,
                "lighter_background" => &mut t.key,
                "bright_foreground" => &mut t.text,
                "dark_foreground" => &mut t.dim,
                "foreground" => &mut t.mods,
                _ => continue,
            };
            *slot = v;
        }
        t
    }

    /// Accent gradient colour at `t` (0 = accent, 1 = green).
    pub fn accent(&self, t: f32, a: f32) -> Rgba {
        let (x, y) = (Rgba::hex(self.a1, a), Rgba::hex(self.a2, a));
        let l = |p: f32, q: f32| p + (q - p) * t;
        Rgba(l(x.0, y.0), l(x.1, y.1), l(x.2, y.2), a)
    }
}

pub fn rgb(c: u32) -> (f32, f32, f32) {
    (((c >> 16) & 0xff) as f32, ((c >> 8) & 0xff) as f32, (c & 0xff) as f32)
}
