//! `~/.config/aosbar/config`: plain `key = value` lines, `#` comments.

use std::path::PathBuf;

pub struct Config {
    /// Bar height in logical pixels.
    pub height: u32,
    /// Font file; empty = the kit's monospace (JetBrains Mono).
    pub font: String,
    pub font_size: f32,
    pub clock: bool,
    pub workspaces: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            height: 34,
            font: String::new(),
            font_size: 13.0,
            clock: true,
            workspaces: true,
        }
    }
}

impl Config {
    /// The bar's height on screen: `height` at the text scale (accessibility).
    pub fn tall(&self) -> u32 {
        (self.height as f32 * aoskit::a11y::A11y::load().text).round() as u32
    }

    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_default();
        base.join("aosbar/config")
    }

    pub fn load() -> Self {
        let mut c = Config::default();
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return c;
        };
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                eprintln!("aosbar: config line {}: expected key = value", n + 1);
                continue;
            };
            let v = v.trim();
            let bool_of = |v: &str| matches!(v, "true" | "yes" | "on" | "1");
            match k.trim() {
                "height" => c.height = v.parse().unwrap_or(c.height).clamp(16, 128),
                "font" => c.font = v.into(),
                "font_size" => c.font_size = v.parse().unwrap_or(c.font_size),
                "clock" => c.clock = bool_of(v),
                "workspaces" => c.workspaces = bool_of(v),
                other => eprintln!("aosbar: config line {}: unknown key '{other}'", n + 1),
            }
        }
        c
    }
}
