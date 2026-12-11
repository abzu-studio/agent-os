//! Colours from the active theme, `~/.config/agent-os/theme/colors.toml`
//! (Omarchy's format: `key = "#rrggbb"`). Missing keys keep the defaults.

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    /// A light theme (`mode = "light"`).
    pub light: bool,
    /// The page colour (`background`), under the Depth wallpaper's light mode.
    pub base: u32,
    pub a1: u32,
    /// The deep end of the accent (`accent_deep`), derived when the theme has none.
    pub a2: u32,
    pub top: u32,
    pub bottom: u32,
    pub text: u32,
    pub dim: u32,
    pub mods: u32,
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Theme {
            light: false,
            base: 0x141419,
            a1: 0x8a93ff,
            a2: 0,
            top: 0x0c1117,
            bottom: 0x05070a,
            text: 0xe6edf3,
            dim: 0x8b98a5,
            mods: 0x9fb3c8,
        };
        let path = std::env::var_os("HOME").unwrap_or_default();
        let text = std::fs::read_to_string(
            std::path::Path::new(&path).join(".config/agent-os/theme/colors.toml"),
        );
        for line in text.unwrap_or_default().lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.trim() == "mode" {
                t.light = v.trim().trim_matches('"') == "light";
                continue;
            }
            let Ok(v) = u32::from_str_radix(v.trim().trim_matches('"').trim_start_matches('#'), 16)
            else {
                continue;
            };
            let slot = match k.trim() {
                "accent" => &mut t.a1,
                "background" => &mut t.base,
                "accent_deep" => &mut t.a2,
                "dark_background" => &mut t.top,
                "darker_background" => &mut t.bottom,
                "bright_foreground" => &mut t.text,
                "dark_foreground" => &mut t.dim,
                "foreground" => &mut t.mods,
                _ => continue,
            };
            *slot = v;
        }
        if t.a2 == 0 {
            let (r, g, b) = rgb(t.a1);
            t.a2 = ((r * 0.45) as u32) << 16 | ((g * 0.45) as u32) << 8 | (b * 0.45) as u32;
        }
        t
    }
}

pub fn rgb(c: u32) -> (f32, f32, f32) {
    (
        ((c >> 16) & 0xff) as f32,
        ((c >> 8) & 0xff) as f32,
        (c & 0xff) as f32,
    )
}
