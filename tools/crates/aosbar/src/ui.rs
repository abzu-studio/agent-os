//! Layout and painting. Pure: takes state, paints a buffer, returns the
//! clickable regions. Nothing here talks to Wayland or Hyprland.

use crate::draw::{Canvas, Rgba, text_width};
use ab_glyph::FontVec;

/// Colours from the active Agent OS theme,
/// `~/.config/agent-os/theme/colors.toml` (Omarchy's format).
#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub bg: u32,
    pub fg: u32,
    pub dim: u32,
    pub accent: u32,
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Theme {
            bg: 0x0e0e10,
            fg: 0xe8e6e3,
            dim: 0x8a8784,
            accent: 0xd97757,
        };
        let home = std::env::var_os("HOME").unwrap_or_default();
        let file = std::path::Path::new(&home).join(".config/agent-os/theme/colors.toml");
        for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let Ok(v) = u32::from_str_radix(v.trim().trim_matches('"').trim_start_matches('#'), 16)
            else {
                continue;
            };
            match k.trim() {
                "dark_background" => t.bg = v,
                "bright_foreground" => t.fg = v,
                "dark_foreground" => t.dim = v,
                "accent" => t.accent = v,
                _ => {}
            }
        }
        t
    }
}

/// Claude's terracotta, and a lighter tint for hover.
const CLAUDE: Rgba = Rgba::hex(0xd97757, 1.0);
const CLAUDE_HOVER: Rgba = Rgba::hex(0xe48a6c, 1.0);
const SPARK: Rgba = Rgba::hex(0xfaf6f0, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Claude,
    Bluetooth,
    Fullscreen,
    Workspace(i32),
}

/// Clickable rectangle in logical pixels.
#[derive(Clone, Copy)]
pub struct Hit {
    pub x0: f32,
    pub x1: f32,
    pub action: Action,
}

pub fn hit_at(hits: &[Hit], x: f64) -> Option<Action> {
    let x = x as f32;
    hits.iter()
        .find(|h| x >= h.x0 && x < h.x1)
        .map(|h| h.action)
}

pub struct View<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub workspaces: &'a [i32],
    pub active: i32,
    pub fullscreen: bool,
    pub clock: Option<&'a str>,
    /// The iPad companion (aospad) has a client connected.
    pub ipad: bool,
    /// BlueZ: None without an adapter, else (powered, devices connected).
    pub bluetooth: Option<(bool, usize)>,
    pub hover: Option<Action>,
    pub font: Option<&'a FontVec>,
    pub font_size: f32,
    pub theme: Theme,
}

/// Paint the bar into `c` (physical pixels) and return the hit regions.
pub fn paint(c: &mut Canvas, v: &View) -> Vec<Hit> {
    let s = v.scale as f32;
    let w = v.width as f32;
    let h = v.height as f32;
    let cy = h / 2.0 * s;
    let mut hits = Vec::with_capacity(v.workspaces.len() + 2);
    let t = v.theme;
    let (fg, hover) = (Rgba::hex(t.fg, 1.0), Rgba::hex(t.fg, 0.08));

    c.clear(Rgba::hex(t.bg, 0.94));
    c.shape(
        (0.0, h * s - s, w * s, h * s),
        Rgba::hex(t.accent, 0.35),
        |_, _| -1.0,
    );

    // Left: workspaces.
    if let Some(font) = v.font {
        let pill_h = (h - 12.0).max(14.0);
        let pill_w = pill_h + 6.0;
        let mut x = 10.0;
        for &ws in v.workspaces {
            let label = ws.to_string();
            let tw = text_width(font, v.font_size * s, &label) / s;
            let pw = pill_w.max(tw + 14.0);
            let action = Action::Workspace(ws);
            let fill = if ws == v.active {
                Some(Rgba::hex(t.accent, 0.28))
            } else if v.hover == Some(action) {
                Some(hover)
            } else {
                None
            };
            if let Some(fill) = fill {
                let y = (h - pill_h) / 2.0;
                c.rect(x * s, y * s, pw * s, pill_h * s, fill);
            }
            let color = if ws == v.active {
                fg
            } else {
                Rgba::hex(t.dim, 1.0)
            };
            c.text(
                font,
                v.font_size * s,
                (x + (pw - tw) / 2.0) * s,
                cy,
                &label,
                color,
            );
            hits.push(Hit {
                x0: x,
                x1: x + pw,
                action,
            });
            x += pw + 4.0;
        }
    }

    // Centre: the Claude button.
    let d = h - 6.0;
    let cx = w / 2.0;
    claude_button(c, cx * s, cy, d / 2.0 * s, v.hover == Some(Action::Claude));
    hits.push(Hit {
        x0: cx - d / 2.0 - 4.0,
        x1: cx + d / 2.0 + 4.0,
        action: Action::Claude,
    });

    // Beside it: the iPad, a tablet whose screen shows the mixer's faders.
    // Dim outline while away; lit screen while the companion is connected.
    let (tw, th, l) = (19.0 * s, 13.0 * s, 1.5 * s);
    let (tx, ty) = ((cx + d / 2.0 + 12.0) * s, cy - th / 2.0);
    let (frame, screen, fader) = if v.ipad {
        (
            Rgba::hex(t.accent, 1.0),
            Rgba::hex(t.accent, 0.9),
            Rgba::hex(t.bg, 1.0),
        )
    } else {
        (
            Rgba::hex(t.dim, 0.7),
            Rgba::hex(t.dim, 0.0),
            Rgba::hex(t.dim, 0.7),
        )
    };
    for (x, y, w, h) in [
        (0.0, 0.0, tw, l),
        (0.0, th - l, tw, l),
        (0.0, 0.0, l, th),
        (tw - l, 0.0, l, th),
    ] {
        c.rect(tx + x, ty + y, w, h, frame);
    }
    let (sx, sy, sw, sh) = (tx + 2.5 * s, ty + 2.5 * s, tw - 5.0 * s, th - 5.0 * s);
    c.rect(sx, sy, sw, sh, screen);
    for (i, f) in [0.45f32, 0.85, 0.6].into_iter().enumerate() {
        let fx = sx + sw * (0.22 + 0.28 * i as f32) - 0.75 * s;
        c.rect(fx, sy + sh * (1.0 - f), 1.5 * s, sh * f, fader);
    }

    // Right: clock, and the fullscreen toggle to its left.
    let mut right = w - 12.0;
    if let (Some(font), Some(clock)) = (v.font, v.clock) {
        let tw = text_width(font, v.font_size * s, clock) / s;
        right -= tw;
        c.text(font, v.font_size * s, right * s, cy, clock, fg);
        right -= 10.0;
    }
    let b = h - 8.0;
    let bx = right - b;
    if v.hover == Some(Action::Fullscreen) {
        c.rect(bx * s, (h - b) / 2.0 * s, b * s, b * s, hover);
    }
    let icon = if v.fullscreen {
        Rgba::hex(t.accent, 1.0)
    } else {
        fg
    };
    fullscreen_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, v.fullscreen, icon);
    hits.push(Hit {
        x0: bx,
        x1: bx + b,
        action: Action::Fullscreen,
    });

    // Left of it: the Bluetooth rune, lit while a device is connected,
    // dim while the radio is off. Opens the Bluetooth panel (aosblue).
    if let Some((on, connected)) = v.bluetooth {
        let bx = bx - 4.0 - b;
        if v.hover == Some(Action::Bluetooth) {
            c.rect(bx * s, (h - b) / 2.0 * s, b * s, b * s, hover);
        }
        let col = match (on, connected) {
            (true, 0) => fg,
            (true, _) => Rgba::hex(t.accent, 1.0),
            _ => Rgba::hex(t.dim, 0.45),
        };
        bluetooth_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, col);
        hits.push(Hit {
            x0: bx,
            x1: bx + b,
            action: Action::Bluetooth,
        });
    }

    hits
}

/// A terracotta disc with a cream twelve-ray spark, after the Claude mark.
fn claude_button(c: &mut Canvas, cx: f32, cy: f32, r: f32, hover: bool) {
    c.square(cx, cy, r, if hover { CLAUDE_HOVER } else { CLAUDE });
    let rays = 12;
    for i in 0..rays {
        let a = std::f32::consts::TAU * i as f32 / rays as f32 - std::f32::consts::FRAC_PI_2;
        // Alternate long and short rays with a slight irregularity, like a
        // hand-drawn spark rather than a perfect asterisk.
        let len = match i % 3 {
            0 => 0.66,
            1 => 0.50,
            _ => 0.58,
        } * r;
        let (dx, dy) = (a.cos(), a.sin());
        let inner = 0.10 * r;
        c.line(
            (cx + dx * inner, cy + dy * inner),
            (cx + dx * len, cy + dy * len),
            0.065 * r,
            SPARK,
        );
    }
    c.square(cx, cy, 0.16 * r, SPARK);
}

/// The Bluetooth rune: a stem with two arrow heads, `half` tall either side.
fn bluetooth_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, col: Rgba) {
    let (w, t) = (half * 0.5, 0.75 * s);
    let x = cx - w * 0.25;
    let pts = [
        (x - w, cy - half * 0.5),
        (x + w, cy + half * 0.5),
        (x, cy + half),
        (x, cy - half),
        (x + w, cy - half * 0.5),
        (x - w, cy + half * 0.5),
    ];
    for p in pts.windows(2) {
        c.line(p[0], p[1], t, col);
    }
}

/// Four corner brackets: pointing out to enter fullscreen, in to leave it.
fn fullscreen_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, active: bool, color: Rgba) {
    let arm = half * 0.55;
    let t = 0.9 * s;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = (cx + sx * half, cy + sy * half);
        // When active, draw the bracket corner pointing inwards.
        let dir = if active { 1.0 } else { -1.0 };
        let (px, py) = if active {
            (corner.0 - sx * arm, corner.1 - sy * arm)
        } else {
            corner
        };
        c.line((px, py), (px + sx * dir * arm, py), t, color);
        c.line((px, py), (px, py + sy * dir * arm), t, color);
    }
}
