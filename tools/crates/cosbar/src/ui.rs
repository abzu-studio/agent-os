//! Layout and painting. Pure: takes state, paints a buffer, returns the
//! clickable regions. Nothing here talks to Wayland or Hyprland.

use crate::draw::{Canvas, Rgba, text_width};
use ab_glyph::FontVec;

pub const BG: Rgba = Rgba::hex(0x0e0e10, 0.94);
const EDGE: Rgba = Rgba::hex(0xffffff, 0.06);
const FG: Rgba = Rgba::hex(0xe8e6e3, 1.0);
const DIM: Rgba = Rgba::hex(0x8a8784, 1.0);
const HOVER: Rgba = Rgba::hex(0xffffff, 0.08);
const PILL: Rgba = Rgba::hex(0xffffff, 0.12);
/// Claude's terracotta, and a lighter tint for hover.
const CLAUDE: Rgba = Rgba::hex(0xd97757, 1.0);
const CLAUDE_HOVER: Rgba = Rgba::hex(0xe48a6c, 1.0);
const SPARK: Rgba = Rgba::hex(0xfaf6f0, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Claude,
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
    pub hover: Option<Action>,
    pub font: Option<&'a FontVec>,
    pub font_size: f32,
}

/// Paint the bar into `c` (physical pixels) and return the hit regions.
pub fn paint(c: &mut Canvas, v: &View) -> Vec<Hit> {
    let s = v.scale as f32;
    let w = v.width as f32;
    let h = v.height as f32;
    let cy = h / 2.0 * s;
    let mut hits = Vec::with_capacity(v.workspaces.len() + 2);

    c.clear(BG);
    c.shape((0.0, h * s - s, w * s, h * s), EDGE, |_, _| -1.0);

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
                Some(PILL)
            } else if v.hover == Some(action) {
                Some(HOVER)
            } else {
                None
            };
            if let Some(fill) = fill {
                let y = (h - pill_h) / 2.0;
                c.round_rect(x * s, y * s, pw * s, pill_h * s, pill_h / 2.0 * s, fill);
            }
            let color = if ws == v.active { FG } else { DIM };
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

    // Right: clock, and the fullscreen toggle to its left.
    let mut right = w - 12.0;
    if let (Some(font), Some(clock)) = (v.font, v.clock) {
        let tw = text_width(font, v.font_size * s, clock) / s;
        right -= tw;
        c.text(font, v.font_size * s, right * s, cy, clock, FG);
        right -= 10.0;
    }
    let b = h - 8.0;
    let bx = right - b;
    if v.hover == Some(Action::Fullscreen) {
        c.round_rect(bx * s, (h - b) / 2.0 * s, b * s, b * s, 7.0 * s, HOVER);
    }
    fullscreen_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, v.fullscreen);
    hits.push(Hit {
        x0: bx,
        x1: bx + b,
        action: Action::Fullscreen,
    });

    hits
}

/// A terracotta disc with a cream twelve-ray spark, after the Claude mark.
fn claude_button(c: &mut Canvas, cx: f32, cy: f32, r: f32, hover: bool) {
    c.circle(cx, cy, r, if hover { CLAUDE_HOVER } else { CLAUDE });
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
        c.capsule(
            (cx + dx * inner, cy + dy * inner),
            (cx + dx * len, cy + dy * len),
            0.065 * r,
            SPARK,
        );
    }
    c.circle(cx, cy, 0.16 * r, SPARK);
}

/// Four corner brackets: pointing out to enter fullscreen, in to leave it.
fn fullscreen_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, active: bool) {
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
        c.capsule((px, py), (px + sx * dir * arm, py), t, FG);
        c.capsule((px, py), (px, py + sy * dir * arm), t, FG);
    }
}
