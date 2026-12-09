//! Layout, painting and hit testing, in logical pixels (times `scale` when
//! drawn). The panel floats inside a transparent margin that holds its glow.

use ab_glyph::FontVec;

use crate::draw::{Canvas, Rgba, text_width};
use crate::pa::{INPUTS, Model, STRIPS};
use crate::theme::Theme;

const MARGIN: f32 = 28.0;
const PAD: f32 = 28.0;
const CW: f32 = 118.0;
const CH: f32 = 392.0;
const GAP: f32 = 12.0;
const BUS_GAP: f32 = 36.0;
const TOP: f32 = MARGIN + PAD + 52.0;
const FADER: (f32, f32) = (74.0, 294.0);
const TRAY: f32 = 78.0;
const SEGS: usize = 24;

pub const W: f32 = 2.0 * (MARGIN + PAD) + 6.0 * CW + 5.0 * GAP + BUS_GAP;
pub const H: f32 = 2.0 * (MARGIN + PAD) + 52.0 + CH + 16.0 + TRAY;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Close,
    Fader(usize),
    Device(usize),
    Route(usize, usize),
    Mute(usize),
    App(usize),
    Card(usize),
    Tray,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drag {
    Fader(usize),
    /// App index and pointer position.
    App(usize, f32, f32),
}

pub struct View<'a> {
    pub m: &'a Model,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    pub hover: Option<Hit>,
    pub drag: Option<Drag>,
}

pub type Rect = (f32, f32, f32, f32);

fn card_x(i: usize) -> f32 {
    MARGIN + PAD + i as f32 * (CW + GAP) + if i >= INPUTS { BUS_GAP } else { 0.0 }
}

/// Fader position for pointer height `y` on strip `i`.
pub fn fader_value(y: f32) -> f32 {
    ((TOP + FADER.1 - y) / (FADER.1 - FADER.0)).clamp(0.0, 1.0)
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

/// Meter rectangles, in logical pixels.
pub fn meter_rect(i: usize) -> Rect {
    (card_x(i) + 82.0, TOP + FADER.0, 8.0, FADER.1 - FADER.0)
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
}

impl P<'_, '_> {
    fn rr(&mut self, (x, y, w, h): Rect, r: f32, col: Rgba) {
        let s = self.v.scale;
        self.c.round_rect(x * s, y * s, w * s, h * s, r * s, col);
    }
    fn text(&mut self, x: f32, cy: f32, size: f32, s: &str, col: Rgba) {
        let k = self.v.scale;
        self.c.text(self.v.font, size * k, x * k, cy * k, s, col);
    }
    fn width(&self, size: f32, s: &str) -> f32 {
        text_width(self.v.font, size, s)
    }
    fn centre(&mut self, cx: f32, cy: f32, size: f32, s: &str, col: Rgba) {
        let w = self.width(size, s);
        self.text(cx - w / 2.0, cy, size, s, col);
    }
    /// Shorten `s` with an ellipsis to fit `max` pixels.
    fn fit(&self, size: f32, s: &str, max: f32) -> String {
        let mut out: String = s.into();
        while self.width(size, &out) > max && out.pop().is_some() {
            out = out.trim_end().to_owned();
            if self.width(size, &(out.clone() + "…")) <= max {
                return out + "…";
            }
        }
        out
    }
    /// A pill button; `on` fills it with `col`.
    fn pill(&mut self, r: Rect, label: &str, on: bool, hover: bool, col: u32) {
        let t = self.v.t;
        if on {
            self.c.glow(
                r.0 * self.v.scale,
                r.1 * self.v.scale,
                r.2 * self.v.scale,
                r.3 * self.v.scale,
                r.3 / 2.0 * self.v.scale,
                10.0 * self.v.scale,
                Rgba::hex(col, 0.25),
            );
        }
        let fill = if on {
            Rgba::hex(col, 0.9)
        } else {
            Rgba::hex(t.text, if hover { 0.12 } else { 0.06 })
        };
        self.rr(r, r.3 / 2.0, fill);
        let fg = if on {
            Rgba::hex(t.dark, 1.0)
        } else {
            Rgba::hex(if hover { t.text } else { t.fg }, 1.0)
        };
        self.centre(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, 11.0, label, fg);
    }
}

pub fn paint(c: &mut Canvas, v: &View) -> Vec<(Rect, Hit)> {
    let (t, m) = (v.t, v.m);
    let s = v.scale;
    let mut hits = Vec::new();
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let (pw, ph) = (W - 2.0 * MARGIN, H - 2.0 * MARGIN);
    c.glow(
        MARGIN * s,
        (MARGIN + 6.0) * s,
        pw * s,
        ph * s,
        22.0 * s,
        MARGIN * s,
        Rgba::hex(0x000000, 0.45),
    );
    let mut p = P { c, v };
    p.rr((MARGIN, MARGIN, pw, ph), 22.0, Rgba::hex(t.bg, 0.94));
    p.c.ring(
        MARGIN * s,
        MARGIN * s,
        pw * s,
        ph * s,
        22.0 * s,
        s,
        Rgba::hex(t.text, 0.08),
    );

    // Header: title, live dot, close button.
    let hy = MARGIN + PAD + 14.0;
    p.text(MARGIN + PAD, hy, 22.0, "Mixer", Rgba::hex(t.text, 1.0));
    let tw = p.width(22.0, "Mixer");
    p.c.circle(
        (MARGIN + PAD + tw + 14.0) * s,
        hy * s,
        3.5 * s,
        Rgba::hex(t.green, 1.0),
    );
    p.text(
        MARGIN + PAD + tw + 24.0,
        hy + 1.0,
        12.0,
        "Claude OS audio",
        Rgba::hex(t.dim, 1.0),
    );
    let close = (W - MARGIN - PAD - 28.0, hy - 14.0, 28.0, 28.0);
    let hov = v.hover == Some(Hit::Close);
    p.rr(
        close,
        14.0,
        Rgba::hex(t.text, if hov { 0.14 } else { 0.06 }),
    );
    let (cx, cy, d) = (close.0 + 14.0, close.1 + 14.0, 4.5);
    for k in [-1.0, 1.0] {
        p.c.capsule(
            ((cx - d) * s, (cy - d * k) * s),
            ((cx + d) * s, (cy + d * k) * s),
            0.9 * s,
            Rgba::hex(t.text, 0.9),
        );
    }
    hits.push((close, Hit::Close));
    let bx = card_x(INPUTS) - BUS_GAP / 2.0 - GAP / 2.0;
    p.text(card_x(0), TOP - 14.0, 10.0, "INPUTS", Rgba::hex(t.dim, 0.8));
    p.text(
        card_x(INPUTS),
        TOP - 14.0,
        10.0,
        "OUTPUTS",
        Rgba::hex(t.dim, 0.8),
    );
    p.rr(
        (bx, TOP + 12.0, 1.0, CH - 24.0),
        0.5,
        Rgba::hex(t.text, 0.08),
    );

    let drop = match v.drag {
        Some(Drag::App(_, x, y)) => match hit_cards(x, y) {
            Some(i) if (1..INPUTS).contains(&i) => Some(i),
            _ => None,
        },
        _ => None,
    };
    for (i, (st, (_, label))) in m.strips.iter().zip(STRIPS).enumerate() {
        let (x, y) = (card_x(i), TOP);
        let hover = |h: Hit| v.hover == Some(h) && v.drag.is_none();
        let card = (x, y, CW, CH);
        p.rr(
            card,
            16.0,
            Rgba::hex(t.light, if i >= INPUTS { 0.7 } else { 1.0 }),
        );
        if drop == Some(i) {
            p.c.glow(
                x * s,
                y * s,
                CW * s,
                CH * s,
                16.0 * s,
                14.0 * s,
                Rgba::hex(t.accent, 0.35),
            );
            p.c.ring(
                x * s,
                y * s,
                CW * s,
                CH * s,
                16.0 * s,
                2.0 * s,
                Rgba::hex(t.accent, 1.0),
            );
        }
        p.text(x + 16.0, y + 26.0, 15.0, label, Rgba::hex(t.text, 1.0));
        let dev = i == 0 || i == INPUTS;
        let sub_col = if dev && hover(Hit::Device(i)) {
            t.accent
        } else {
            t.dim
        };
        let sub = p.fit(11.5, &st.sub, CW - 32.0 - if dev { 10.0 } else { 0.0 });
        p.text(x + 16.0, y + 46.0, 11.5, &sub, Rgba::hex(sub_col, 1.0));
        if dev {
            let ax = x + 20.0 + p.width(11.5, &sub);
            p.c.capsule(
                (ax * s, (y + 44.0) * s),
                ((ax + 3.0) * s, (y + 47.0) * s),
                0.7 * s,
                Rgba::hex(sub_col, 1.0),
            );
            p.c.capsule(
                ((ax + 3.0) * s, (y + 47.0) * s),
                ((ax + 6.0) * s, (y + 44.0) * s),
                0.7 * s,
                Rgba::hex(sub_col, 1.0),
            );
            hits.push(((x + 10.0, y + 36.0, CW - 20.0, 20.0), Hit::Device(i)));
        }

        // Fader: track, fill up to the knob, knob.
        let (ft, fb) = (y + FADER.0, y + FADER.1);
        let tx = x + 46.0;
        let ky = fb - st.vol * (fb - ft);
        let active = matches!(v.drag, Some(Drag::Fader(d)) if d == i) || hover(Hit::Fader(i));
        p.c.capsule(
            (tx * s, ft * s),
            (tx * s, fb * s),
            3.0 * s,
            Rgba::hex(t.text, 0.08),
        );
        let fill = if st.mute {
            Rgba::hex(t.dim, 0.5)
        } else {
            Rgba::hex(t.accent, 1.0)
        };
        p.c.capsule((tx * s, ky * s), (tx * s, fb * s), 3.0 * s, fill);
        for k in 0..=4 {
            let ty = ft + (fb - ft) * k as f32 / 4.0;
            p.rr(
                (tx - 16.0, ty - 0.5, 6.0, 1.0),
                0.5,
                Rgba::hex(t.text, 0.18),
            );
        }
        if active {
            p.c.glow(
                (tx - 19.0) * s,
                (ky - 9.0) * s,
                38.0 * s,
                18.0 * s,
                9.0 * s,
                12.0 * s,
                Rgba::hex(t.accent, 0.35),
            );
        }
        p.rr(
            (tx - 19.0, ky - 9.0, 38.0, 18.0),
            9.0,
            Rgba::hex(t.text, 0.96),
        );
        p.rr(
            (tx - 8.0, ky - 1.0, 16.0, 2.0),
            1.0,
            Rgba::hex(if st.mute { t.dim } else { t.accent }, 1.0),
        );
        hits.push(((x + 14.0, ft - 12.0, 64.0, fb - ft + 24.0), Hit::Fader(i)));

        let db = if st.mute {
            "MUTED".to_owned()
        } else if st.vol < 0.001 {
            "-inf dB".to_owned()
        } else {
            format!("{:+.1} dB", 60.0 * st.vol.log10())
        };
        let dc = if st.mute { t.red } else { t.text };
        p.centre(x + CW / 2.0, y + 316.0, 13.0, &db, Rgba::hex(dc, 1.0));

        // Route pills (inputs) or the bus badge (outputs), then mute.
        let row = y + 334.0;
        let routes: Vec<usize> = (0..2).filter(|&b| st.route[b].is_some()).collect();
        if i < INPUTS {
            let w =
                (CW - 24.0 - 6.0 * (routes.len().max(1) - 1) as f32) / routes.len().max(1) as f32;
            for (n, &b) in routes.iter().enumerate() {
                let r = (x + 12.0 + n as f32 * (w + 6.0), row, w, 24.0);
                let on = st.route[b].is_some_and(|r| r.1);
                let label = if routes.len() == 1 {
                    ["A  Phones", "B  Stream"][b]
                } else {
                    ["A", "B"][b]
                };
                p.pill(
                    r,
                    label,
                    on,
                    hover(Hit::Route(i, b)),
                    if b == 0 { t.accent } else { t.green },
                );
                hits.push((r, Hit::Route(i, b)));
            }
        } else {
            let r = (x + 12.0, row, CW - 24.0, 24.0);
            p.c.ring(
                r.0 * s,
                r.1 * s,
                r.2 * s,
                r.3 * s,
                12.0 * s,
                s,
                Rgba::hex(t.text, 0.12),
            );
            p.centre(
                x + CW / 2.0,
                row + 12.0,
                11.0,
                ["BUS A", "BUS B"][i - INPUTS],
                Rgba::hex(t.dim, 1.0),
            );
        }
        let r = (x + 12.0, y + 364.0, CW - 24.0, 24.0);
        p.pill(r, "MUTE", st.mute, hover(Hit::Mute(i)), t.red);
        hits.push((r, Hit::Mute(i)));
        hits.push((card, Hit::Card(i)));
    }

    // Now playing tray: one chip per app, drag onto a strip to route it.
    let ty = TOP + CH + 16.0;
    let tray = (MARGIN + PAD, ty, pw - 2.0 * PAD, TRAY);
    p.rr(tray, 16.0, Rgba::hex(t.dark, 0.7));
    let hint = if m.apps.is_empty() {
        "NOTHING PLAYING"
    } else {
        "NOW PLAYING  ·  drag an app onto Game, Chat or Music"
    };
    p.text(tray.0 + 16.0, ty + 18.0, 10.0, hint, Rgba::hex(t.dim, 0.9));
    let mut cx = tray.0 + 12.0;
    let mut floating = None;
    for (n, a) in m.apps.iter().enumerate() {
        let to = a.strip.map_or("Direct", |i| STRIPS[i].1);
        let name = p.fit(12.0, &a.name, 150.0);
        let w = p.width(12.0, &name) + p.width(11.0, to) + 46.0;
        if cx + w > tray.0 + tray.2 - 12.0 {
            break;
        }
        let r = (cx, ty + 32.0, w, 32.0);
        cx += w + 8.0;
        hits.push((r, Hit::App(n)));
        if let Some(Drag::App(d, px, py)) = v.drag
            && d == n
        {
            p.rr(r, 16.0, Rgba::hex(t.text, 0.04));
            floating = Some((
                (px - w / 2.0, py - 16.0, w, 32.0),
                name,
                to,
                a.strip.is_some(),
            ));
            continue;
        }
        chip(
            &mut p,
            r,
            &name,
            to,
            a.strip.is_some(),
            v.hover == Some(Hit::App(n)),
        );
    }
    hits.push((tray, Hit::Tray));
    if let Some((r, name, to, routed)) = floating {
        p.c.glow(
            r.0 * s,
            (r.1 + 4.0) * s,
            r.2 * s,
            r.3 * s,
            16.0 * s,
            16.0 * s,
            Rgba::hex(0x000000, 0.5),
        );
        chip(&mut p, r, &name, to, routed, true);
    }
    hits
}

fn chip(p: &mut P, r: Rect, name: &str, to: &str, routed: bool, hover: bool) {
    let t = p.v.t;
    let s = p.v.scale;
    p.rr(r, 16.0, Rgba::hex(t.light, 1.0));
    if hover {
        p.c.ring(
            r.0 * s,
            r.1 * s,
            r.2 * s,
            r.3 * s,
            16.0 * s,
            s,
            Rgba::hex(t.accent, 0.8),
        );
    }
    p.c.circle(
        (r.0 + 15.0) * s,
        (r.1 + 16.0) * s,
        4.0 * s,
        Rgba::hex(if routed { t.accent } else { t.dim }, 1.0),
    );
    p.text(r.0 + 26.0, r.1 + 16.0, 12.0, name, Rgba::hex(t.text, 1.0));
    let w = p.width(11.0, to);
    p.text(
        r.0 + r.2 - w - 12.0,
        r.1 + 16.0,
        11.0,
        to,
        Rgba::hex(t.dim, 1.0),
    );
}

fn hit_cards(x: f32, y: f32) -> Option<usize> {
    (0..STRIPS.len())
        .find(|&i| (card_x(i)..card_x(i) + CW).contains(&x) && (TOP..TOP + CH).contains(&y))
}

/// Draw the level meters (post-fader peaks, dB scale) over a clean background.
pub fn meters(c: &mut Canvas, t: &Theme, scale: f32, peaks: &[f32; 6]) {
    let s = scale;
    for (i, &pk) in peaks.iter().enumerate() {
        let (x, y, w, h) = meter_rect(i);
        let lit = ((20.0 * pk.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
        let seg = (h - (SEGS - 1) as f32 * 2.0) / SEGS as f32;
        for k in 0..SEGS {
            let f = (k as f32 + 0.5) / SEGS as f32;
            let sy = y + h - (k + 1) as f32 * seg - k as f32 * 2.0;
            let col = if f > 0.9 {
                t.red
            } else if f > 0.75 {
                t.yellow
            } else {
                t.green
            };
            let a = if f <= lit { 1.0 } else { 0.08 };
            c.round_rect(x * s, sy * s, w * s, seg * s, 1.5 * s, Rgba::hex(col, a));
        }
    }
}
