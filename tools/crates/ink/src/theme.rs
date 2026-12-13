//! Colours from the active theme, `~/.config/agent-os/theme/colors.toml`
//! (Omarchy's format: `key = "#rrggbb"`). Missing keys keep the defaults.
//! The accessibility settings ([`crate::a11y`]) apply on top: high contrast and
//! colour-blind safe colours change what [`Theme::load`] returns.

#[derive(Clone, Copy)]
pub struct Theme {
    pub accent: u32,
    /// Where active fills start; they rise to `accent` (`accent_deep`).
    pub deep: u32,
    pub green: u32,
    pub yellow: u32,
    /// The colour beside the accent: agents' own load, agents waiting on you,
    /// warnings (`signal`; themes without it use `yellow`).
    pub signal: u32,
    pub red: u32,
    pub bg: u32,
    pub dark: u32,
    pub light: u32,
    pub fg: u32,
    pub dim: u32,
    pub text: u32,
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Theme {
            accent: 0x8a93ff,
            deep: 0,
            green: 0x00ff99,
            yellow: 0xffcc66,
            signal: 0,
            red: 0xff5f7a,
            bg: 0x121a23,
            dark: 0x0c1117,
            light: 0x17222e,
            fg: 0x9fb3c8,
            dim: 0x8b98a5,
            text: 0xe6edf3,
        };
        let home = std::env::var_os("HOME").unwrap_or_default();
        let file = std::path::Path::new(&home).join(".config/agent-os/theme/colors.toml");
        for (k, v) in std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('='))
        {
            let Ok(v) = u32::from_str_radix(v.trim().trim_matches('"').trim_start_matches('#'), 16)
            else {
                continue;
            };
            *match k.trim() {
                "accent" => &mut t.accent,
                "accent_deep" => &mut t.deep,
                "green" => &mut t.green,
                "yellow" => &mut t.yellow,
                "signal" => &mut t.signal,
                "red" => &mut t.red,
                "background" => &mut t.bg,
                "dark_background" => &mut t.dark,
                "lighter_background" => &mut t.light,
                "foreground" => &mut t.fg,
                "dark_foreground" => &mut t.dim,
                "bright_foreground" => &mut t.text,
                _ => continue,
            } = v;
        }
        if t.signal == 0 {
            t.signal = t.yellow;
        }
        if t.deep == 0 {
            t.deep = crate::deep(t.accent);
        }
        t.adapt(crate::a11y::A11y::load());
        t
    }

    /// The colours under the accessibility settings.
    pub fn adapt(&mut self, a: crate::a11y::A11y) {
        let light = self.light();
        if a.safe {
            // Okabe and Ito's blue-green and vermillion: apart for every kind of colour vision.
            (self.green, self.red) = if light {
                (0x007a5c, 0xb84a00)
            } else {
                (0x2fc39b, 0xf27a2e)
            };
        }
        if a.contrast {
            let (paper, ink) = if light { (0xffffff, 0) } else { (0, 0xffffff) };
            (self.bg, self.dark, self.light) = (paper, paper, crate::mix(paper, ink, 0.14));
            (self.text, self.fg, self.dim) = (ink, ink, crate::mix(ink, paper, 0.18));
            for c in [
                &mut self.accent,
                &mut self.green,
                &mut self.yellow,
                &mut self.signal,
                &mut self.red,
            ] {
                *c = crate::a11y::legible(*c, paper, ink, 7.0);
            }
            // Flat fills: a gradient's dark end would sink into the black.
            self.deep = self.accent;
        }
    }

    /// A light theme: its background is nearer white than black.
    pub fn light(&self) -> bool {
        crate::a11y::ratio(self.bg, 0) > crate::a11y::ratio(self.bg, 0xffffff)
    }

    /// The colours by their `colors.toml` names, for front ends that are not drawn
    /// with the kit (the companion app's CSS).
    pub fn named(&self) -> [(&'static str, u32); 12] {
        [
            ("accent", self.accent),
            ("accent_deep", self.deep),
            ("green", self.green),
            ("yellow", self.yellow),
            ("signal", self.signal),
            ("red", self.red),
            ("background", self.bg),
            ("dark_background", self.dark),
            ("lighter_background", self.light),
            ("foreground", self.fg),
            ("dark_foreground", self.dim),
            ("bright_foreground", self.text),
        ]
    }
}
