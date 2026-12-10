//! The cards: one per activity, stacked, square, in the theme's colours.
//! Controls appear on the card under the pointer.

use crate::draw::{Canvas, Rgba, text_width};
use crate::media::{Cmd, Player, Src};
use crate::theme::Theme;
use ab_glyph::FontVec;
use std::time::Instant;

pub const W: f32 = 360.0;
pub const H: f32 = 84.0;
pub const GAP: f32 = 8.0;
const PAD: f32 = 14.0;
const ART: f32 = 56.0;
const TX: f32 = PAD + ART + 14.0;
const BTN: f32 = 28.0;
/// How much of the tint covers the blurred desktop (the rest shows through).
const GLASS: f32 = 0.7;

pub type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Prev(usize),
    Toggle(usize),
    Next(usize),
}

impl Hit {
    pub fn split(self) -> (usize, Cmd) {
        match self {
            Hit::Prev(i) => (i, Cmd::Prev),
            Hit::Toggle(i) => (i, Cmd::Toggle),
            Hit::Next(i) => (i, Cmd::Next),
        }
    }
}

pub struct View<'a> {
    pub players: &'a [&'a Player],
    pub now: Instant,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    /// Pointer position, when it is over the cards.
    pub pointer: Option<(f32, f32)>,
    pub arts: &'a crate::art::Arts,
}

pub fn height(n: usize) -> f32 {
    n.max(1) as f32 * (H + GAP) - GAP
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
        .map(|h| h.1)
}

fn mmss(us: u64) -> String {
    let s = us / 1_000_000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `text` cut to `w` pixels with an ellipsis.
fn fit(font: &FontVec, size: f32, text: &str, w: f32) -> String {
    if text_width(font, size, text) <= w {
        return text.into();
    }
    let mut s: String = text.into();
    while !s.is_empty() && text_width(font, size, &format!("{s}…")) > w {
        s.pop();
    }
    format!("{}…", s.trim_end())
}

pub fn paint(c: &mut Canvas, v: &View) -> Vec<(Rect, Hit)> {
    let (t, f, s) = (v.t, v.font, v.scale);
    let col = |rgb: u32, a: f32| Rgba::hex(rgb, a);
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let mut hits = Vec::new();
    for (i, p) in v.players.iter().enumerate() {
        let y0 = i as f32 * (H + GAP);
        let hover = v.pointer.is_some_and(|q| q.1 >= y0 && q.1 < y0 + H);
        // Scaled helpers: logical coordinates in, pixels out.
        let rect = |c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, k: Rgba| {
            c.rect(x * s, (y0 + y) * s, w * s, h * s, k)
        };
        let accent = col(if p.playing { t.accent } else { t.dim }, 1.0);

        // Body: glass over the compositor's blur; a hairline only under the pointer.
        let px = |v: f32| (v * s).round() as usize;
        c.glass(0, px(y0), px(W), px(H), col(t.bg, GLASS), 10.0 * s);
        if hover {
            // Hovered: a lighter pane, no outline.
            c.rect(0.0, y0 * s, W * s, H * s, col(t.fg, 0.06));
        }
        rect(c, 0.0, 0.0, 3.0, H, accent);

        // The tile: equalizer bars for an app, the Bluetooth rune for a phone.
        rect(c, PAD, PAD, ART, ART, col(t.dark, 1.0));
        let (cx, cy) = (PAD + ART / 2.0, y0 + PAD + ART / 2.0);
        match p.src {
            _ if let Some(a) = v.arts.get(&p.art) => {
                c.image(PAD * s, (y0 + PAD) * s, ART * s, a);
                if !p.playing {
                    rect(c, PAD, PAD, ART, ART, col(t.dark, 0.45));
                }
            }
            Src::Mpris => {
                for (k, hgt) in [0.45f32, 1.0, 0.7, 0.85].iter().enumerate() {
                    let h = 24.0 * hgt;
                    let x = cx - 13.0 + k as f32 * 7.0;
                    c.rect(x * s, (cy + 12.0 - h) * s, 5.0 * s, h * s, accent);
                }
            }
            Src::Bt => {
                let pts = [
                    (cx - 7.0, cy - 6.0),
                    (cx + 6.0, cy + 6.0),
                    (cx, cy + 12.0),
                    (cx, cy - 12.0),
                    (cx + 6.0, cy - 6.0),
                    (cx - 7.0, cy + 6.0),
                ];
                for w in pts.windows(2) {
                    c.line(
                        (w[0].0 * s, w[0].1 * s),
                        (w[1].0 * s, w[1].1 * s),
                        1.0 * s,
                        accent,
                    );
                }
            }
        }

        // Controls on hover; they take the right side of the text column.
        let right = if hover {
            let bx = W - PAD - 3.0 * BTN;
            for (k, h) in [Hit::Prev(i), Hit::Toggle(i), Hit::Next(i)]
                .into_iter()
                .enumerate()
            {
                let r = (bx + k as f32 * BTN, y0 + 22.0, BTN, BTN);
                let on = v
                    .pointer
                    .is_some_and(|q| hit(&[(r, h)], q.0, q.1).is_some());
                // The liquid-glass kit's Button, square; tinted under the pointer.
                let l = aosglass::button(
                    r,
                    on as u8 as f32,
                    0.0,
                    (t.light, if on { 0.8 } else { 0.25 }),
                );
                let (cw, ch) = (c.w, c.h);
                aosglass::lens(c.buf, cw, ch, s, &l, t.bg);
                icon(
                    c,
                    h,
                    p.playing,
                    (r.0 + BTN / 2.0) * s,
                    (r.1 + BTN / 2.0) * s,
                    s,
                    col(if on { t.text } else { t.fg }, 1.0),
                );
                hits.push((r, h));
            }
            bx - 8.0
        } else {
            W - PAD
        };

        let line = |c: &mut Canvas, size: f32, y: f32, text: &str, k: u32, w: f32| {
            c.text(
                f,
                size * s,
                TX * s,
                (y0 + y) * s,
                &fit(f, size * s, text, w * s),
                col(k, 1.0),
            );
        };
        let time = if p.len > 0 {
            format!("{} / {}", mmss(p.position(v.now)), mmss(p.len))
        } else {
            String::new()
        };
        let tw = text_width(f, 10.5 * s, &time) / s;
        if !hover {
            c.text(
                f,
                10.5 * s,
                (W - PAD - tw) * s,
                (y0 + 20.0) * s,
                &time,
                col(t.fg, 0.8),
            );
        }
        let label = format!(
            "{}{}",
            p.source.to_uppercase(),
            if p.src == Src::Bt {
                "  ·  BLUETOOTH"
            } else {
                ""
            }
        );
        let lw = if hover {
            right - TX
        } else {
            W - PAD - tw - 12.0 - TX
        };
        // fg, not dim: the dim colour drowns on glass over a light window.
        line(c, 10.5, 20.0, &label, t.fg, lw);
        let title = if p.title.is_empty() {
            "Playing"
        } else {
            &p.title
        };
        line(c, 15.0, 41.0, title, t.text, right - TX);
        line(c, 12.0, 59.0, &p.artist, t.fg, right - TX);

        // Progress along the bottom of the text column.
        if p.len > 0 {
            let w = W - PAD - TX;
            let done = (p.position(v.now) as f32 / p.len as f32).clamp(0.0, 1.0);
            rect(c, TX, 71.0, w, 2.0, col(t.light, 1.0));
            rect(c, TX, 71.0, w * done, 2.0, accent);
        }
    }
    hits
}

fn icon(c: &mut Canvas, h: Hit, playing: bool, x: f32, y: f32, s: f32, k: Rgba) {
    let tri = |c: &mut Canvas, x: f32, dir: f32| {
        c.poly(
            &[
                (x - 4.5 * s * dir, y - 5.5 * s),
                (x + 4.5 * s * dir, y),
                (x - 4.5 * s * dir, y + 5.5 * s),
            ],
            k,
        )
    };
    match h {
        Hit::Prev(_) => {
            c.rect(x - 6.0 * s, y - 5.5 * s, 2.0 * s, 11.0 * s, k);
            tri(c, x + 1.0 * s, -1.0);
        }
        Hit::Next(_) => {
            tri(c, x - 1.0 * s, 1.0);
            c.rect(x + 4.0 * s, y - 5.5 * s, 2.0 * s, 11.0 * s, k);
        }
        Hit::Toggle(_) if playing => {
            c.rect(x - 4.5 * s, y - 6.0 * s, 3.0 * s, 12.0 * s, k);
            c.rect(x + 1.5 * s, y - 6.0 * s, 3.0 * s, 12.0 * s, k);
        }
        Hit::Toggle(_) => tri(c, x + 1.0 * s, 1.0),
    }
}
