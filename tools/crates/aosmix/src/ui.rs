//! Layout, painting and hit testing, in logical pixels (times `scale` when
//! drawn). The panel floats inside a transparent margin that holds its glow.

use ab_glyph::FontVec;
use aosmix::mix::*;

use crate::draw::{Canvas, Rgba, text_width};
use crate::theme::Theme;
use aosmix::pa::{Model, dev_slot};

const MARGIN: f32 = 28.0;
const PAD: f32 = 24.0;
const CW: f32 = 96.0;
const CH: f32 = 510.0;
const GAP: f32 = 8.0;
const TOP_Y: f32 = MARGIN + PAD + 58.0;
/// Fader travel inside a card.
const FT: f32 = 198.0;
const FB: f32 = 394.0;
const ROW: f32 = 58.0;
const TRAY: f32 = 70.0;

/// Strips sit in four groups: hardware in, virtual in, hardware out, virtual out.
const fn card_x(c: usize) -> f32 {
    MARGIN + PAD + c as f32 * (CW + GAP) + [0.0, 20.0, 76.0, 96.0][c / 3]
}

pub const W: f32 = card_x(N - 1) + CW + MARGIN + PAD;
pub const H: f32 = TOP_Y + CH + 14.0 + TRAY + PAD + MARGIN;

/// Knob rows: (param, label). Buses have no gate.
const KNOBS: [(usize, &str); 6] = [
    (GATE, "Gate"),
    (COMP, "Comp"),
    (LOW, "Low"),
    (MID, "Mid"),
    (HIGH, "High"),
    (PAN, "Pan"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Fader(usize),
    Knob(usize, usize),
    Device(usize),
    Route(usize, usize),
    Flag(usize, u32),
    Rec(usize),
    Preset(usize),
    App(usize),
    Card(usize),
    Tray,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drag {
    Fader(usize),
    Knob(usize, usize),
    /// App index and pointer position.
    App(u32, f32, f32),
}

pub struct View<'a> {
    pub m: &'a Model,
    pub s: &'a Shared,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    pub hover: Option<Hit>,
    pub drag: Option<Drag>,
    pub rec: [bool; BUS],
    pub presets: [bool; 4],
    /// How pressed each fader's glass cap is (0 rest, 1 held; springs overshoot).
    pub press: [f32; N],
    /// The knob row whose glass thumb was last held, and how pressed it is.
    pub kpress: (Option<(usize, usize)>, f32),
}

pub type Rect = (f32, f32, f32, f32);

/// Fader value (dB) for pointer height `y`.
pub fn fader_value(y: f32) -> f32 {
    FLOOR + (TOP - FLOOR) * ((TOP_Y + FB - y) / (FB - FT)).clamp(0.0, 1.0)
}

/// Knob value for pointer x on strip `c`.
pub fn knob_value(c: usize, k: usize, x: f32) -> f32 {
    let (lo, hi) = range(k);
    // The glass thumb's middle runs 8.25 px in from each end of the track.
    let x0 = card_x(c) + 44.0 + 8.25;
    lo + (hi - lo) * ((x - x0) / (CW - 54.0 - 16.5)).clamp(0.0, 1.0)
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

/// Meter rectangle (both channels), in logical pixels.
/// The virtual input (Game, Chat, Music) whose card is under (x, y).
pub fn drop_strip(x: f32, y: f32) -> Option<usize> {
    (3..IN).find(|&c| (card_x(c)..card_x(c) + CW).contains(&x) && (TOP_Y..TOP_Y + CH).contains(&y))
}

pub fn meter_rect(c: usize) -> Rect {
    (card_x(c) + CW - 24.0, TOP_Y + FT, 11.0, FB - FT)
}

fn knob_text(k: usize, v: f32) -> String {
    match k {
        GATE if v <= 0.0 => "off".into(),
        GATE => format!("{:.0} dB", -60.0 + 50.0 * v),
        COMP => format!("{:.0}%", v * 100.0),
        PAN if v.abs() < 0.005 => "C".into(),
        PAN => format!("{}{:.0}", if v < 0.0 { "L" } else { "R" }, v.abs() * 100.0),
        _ => format!("{v:+.1}"),
    }
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
}

impl P<'_, '_> {
    fn rect(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let s = self.v.scale;
        self.c.rect(x * s, y * s, w * s, h * s, col);
    }
    /// The accent gradient over `r`: deep to bright, left to right or bottom to top.
    fn grad(&mut self, (x, y, w, h): Rect, up: bool) {
        let (s, t) = (self.v.scale, self.v.t);
        let ab = (Rgba::hex(t.deep, 1.0), Rgba::hex(t.accent, 1.0));
        self.c.grad(x * s, y * s, w * s, h * s, ab, up);
    }
    fn glow(&mut self, (x, y, w, h): Rect, blur: f32, col: Rgba) {
        let s = self.v.scale;
        self.c.glow(x * s, y * s, w * s, h * s, blur * s, col);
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
    /// The liquid-glass kit's Button surface, square: clear glass with a tint.
    fn glass(&mut self, r: Rect, hover: bool, tint: (u32, f32)) {
        let t = self.v.t;
        let mut l = aosglass::button(r, hover as u8 as f32, 0.0, tint);
        // The accent is never flat: it rises from deep to bright through the glass.
        if tint.0 == t.accent {
            (l.tint.0, l.tint_to) = (t.deep, t.accent);
        }
        let (w, h) = (self.c.w, self.c.h);
        aosglass::lens(self.c.buf, w, h, self.v.scale, &l, self.v.t.bg);
    }
    /// A square button; `on` fills it with `col`.
    fn button(&mut self, r: Rect, label: &str, on: bool, hover: bool, col: u32) {
        let t = self.v.t;
        // The liquid-glass kit's Button, square. Minimal: off is just its label;
        // the glass swells in under the pointer, and fills with `col` when on.
        if on {
            self.glass(r, hover, (col, 0.85));
        } else if hover {
            self.glass(r, true, (t.text, aosglass::SELECTED));
        }
        let fg = if on && col == t.accent {
            0xffffff
        } else if on {
            t.dark
        } else if hover {
            t.text
        } else {
            t.dim
        };
        // The label fits inside with room each side, shrinking if it must.
        let size = 10.0 * ((r.2 - 6.0) / self.width(10.0, label)).min(1.0);
        self.centre(
            r.0 + r.2 / 2.0,
            r.1 + r.3 / 2.0,
            size,
            label,
            Rgba::hex(fg, 1.0),
        );
    }
}

/// The panel itself, shadow and glass, with nothing on it: cached, since it never changes.
pub fn background(c: &mut Canvas, v: &View) {
    let (pw, ph) = (W - 2.0 * MARGIN, H - 2.0 * MARGIN);
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let mut p = P { c, v };
    p.glow(
        (MARGIN, MARGIN + 6.0, pw, ph),
        MARGIN,
        Rgba::hex(0x000000, 0.45),
    );
    // Glass over the compositor's blur; denser than the cards (0.7) so the
    // panel's small text stays clear of whatever is behind it.
    let (t, sc) = (v.t, v.scale);
    let px = |q: f32| (q * sc).round() as usize;
    p.c.glass(
        px(MARGIN),
        px(MARGIN),
        px(pw),
        px(ph),
        Rgba::hex(t.bg, 0.86),
        10.0 * sc,
    );
}

/// Everything on the panel, over `bg` (the panel from `background`), or over a
/// fresh background when there is none yet.
pub fn paint(c: &mut Canvas, v: &View, bg: Option<&[u8]>) -> Vec<(Rect, Hit)> {
    let (t, m, sh) = (v.t, v.m, v.s);
    let mut hits = Vec::new();
    let pw = W - 2.0 * MARGIN;
    match bg {
        Some(b) if b.len() == c.buf.len() => c.buf.copy_from_slice(b),
        _ => background(c, v),
    }
    let mut p = P { c, v };
    let hover = |h: Hit| v.hover == Some(h) && v.drag.is_none();

    // Header: the title, and the presets on the right. The engine state shows
    // only when something is wrong; Esc or Super+Shift+M closes the mixer.
    let (x0, hy) = (MARGIN + PAD, MARGIN + PAD + 14.0);
    p.text(x0, hy, 15.0, "Mixer", Rgba::hex(t.text, 1.0));
    if !m.virt.iter().all(Option::is_some) {
        let tw = p.width(15.0, "Mixer");
        let off = "Engine off: systemctl --user start aosmix";
        p.text(x0 + tw + 12.0, hy + 1.0, 12.0, off, Rgba::hex(t.red, 1.0));
    }
    let px = W - MARGIN - PAD - 4.0 * 28.0 + 2.0;
    for (i, &saved) in v.presets.iter().enumerate() {
        let r = (px + i as f32 * 28.0, hy - 13.0, 26.0, 26.0);
        p.button(
            r,
            &(i + 1).to_string(),
            false,
            hover(Hit::Preset(i)),
            t.accent,
        );
        if saved {
            p.rect(
                (r.0 + 10.0, r.1 + r.3 - 4.0, 6.0, 2.0),
                Rgba::hex(t.accent, 1.0),
            );
        }
        hits.push((r, Hit::Preset(i)));
    }

    for (g, label) in ["Hardware in", "Virtual in", "Hardware out", "Virtual out"]
        .iter()
        .enumerate()
    {
        p.text(
            card_x(3 * g),
            TOP_Y - 14.0,
            11.0,
            label,
            Rgba::hex(t.dim, 1.0),
        );
    }

    let drop = match v.drag {
        Some(Drag::App(_, x, y)) => drop_strip(x, y),
        _ => None,
    };
    let solo = (0..IN).any(|c| sh.flags(c) & SOLO != 0);
    for c in 0..N {
        strip(&mut p, &mut hits, c, drop, solo);
    }

    // Now playing tray: one chip per app, drag onto a virtual input to route it.
    let ty = TOP_Y + CH + 14.0;
    let tray = (x0, ty, pw - 2.0 * PAD, TRAY);
    let hint = match v.hover {
        Some(Hit::Preset(i)) => format!(
            "Preset {}  ·  click to load, right-click to save the current mix",
            i + 1
        ),
        Some(Hit::Rec(_)) => "Record  ·  saves this bus to ~/Music/aosmix as FLAC".into(),
        Some(Hit::Knob(..) | Hit::Fader(_)) => "Drag or scroll  ·  right-click resets".into(),
        _ if m.apps.is_empty() => "Nothing playing".into(),
        _ => "Playing  ·  drag an app onto Game, Chat or Music".into(),
    };
    p.text(tray.0, ty + 15.0, 11.0, &hint, Rgba::hex(t.dim, 1.0));
    let mut cx = tray.0;
    let mut floating = None;
    for (n, a) in m.apps.iter().enumerate() {
        let to = match (a.gone, a.strip) {
            (Some(_), _) => "Paused",
            (_, s) => s.map_or("Direct", |i| NAMES[i]),
        };
        let name = p.fit(12.0, &a.name, 150.0);
        let w = p.width(12.0, &name) + p.width(11.0, to) + 46.0;
        if cx + w > tray.0 + tray.2 - 10.0 {
            break;
        }
        let r = (cx, ty + 28.0, w, 30.0);
        cx += w + 8.0;
        hits.push((r, Hit::App(n)));
        if let Some(Drag::App(d, px, py)) = v.drag
            && d == a.idx
        {
            p.rect(r, Rgba::hex(t.text, 0.04));
            floating = Some((
                (px - w / 2.0, py - 15.0, w, 30.0),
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
        p.glow((r.0, r.1 + 4.0, r.2, r.3), 16.0, Rgba::hex(0x000000, 0.5));
        chip(&mut p, r, &name, to, routed, true);
    }
    hits
}

/// The strip a hit belongs to.
fn strip_of(h: Hit) -> Option<usize> {
    match h {
        Hit::Fader(c) | Hit::Knob(c, _) | Hit::Device(c) | Hit::Route(c, _) => Some(c),
        Hit::Flag(c, _) | Hit::Card(c) => Some(c),
        Hit::Rec(b) => Some(IN + b),
        _ => None,
    }
}

fn chip(p: &mut P, r: Rect, name: &str, to: &str, routed: bool, hover: bool) {
    let t = p.v.t;
    // A glass chip, as the kit's Button; the accent tints it under the pointer.
    p.glass(
        r,
        hover,
        if hover {
            (t.accent, 0.25)
        } else {
            (t.light, 0.7)
        },
    );
    p.rect(
        (r.0 + 11.0, r.1 + 11.0, 8.0, 8.0),
        Rgba::hex(if routed { t.accent } else { t.dim }, 1.0),
    );
    p.text(r.0 + 26.0, r.1 + 15.0, 12.0, name, Rgba::hex(t.text, 1.0));
    let w = p.width(11.0, to);
    p.text(
        r.0 + r.2 - w - 12.0,
        r.1 + 15.0,
        11.0,
        to,
        Rgba::hex(t.dim, 1.0),
    );
}

/// Draw the stereo level meters (post-fader peaks, -60..0 dB) over a clean
/// background: two thin continuous bars, green, then yellow and red near the top.
pub fn meters(c: &mut Canvas, t: &Theme, s: f32, peaks: &[[f32; 2]; N]) {
    for (i, pk) in peaks.iter().enumerate() {
        let (x, y, _, h) = meter_rect(i);
        for (side, &v) in pk.iter().enumerate() {
            let lit = ((20.0 * v.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
            let mx = (x + 2.0 + side as f32 * 5.0) * s;
            c.rect(mx, y * s, 3.0 * s, h * s, Rgba::hex(t.text, 0.06));
            for (lo, hi, col) in [
                (0.0, 0.75, t.green),
                (0.75, 0.9, t.yellow),
                (0.9, 1.0, t.red),
            ] {
                let top = lit.min(hi);
                if top > lo {
                    let (y0, y1) = (y + h * (1.0 - top), y + h * (1.0 - lo));
                    c.rect(mx, y0 * s, 3.0 * s, (y1 - y0) * s, Rgba::hex(col, 0.9));
                }
            }
        }
    }
}

/// Repaint strip `c` alone over `bg` (the panel with no strips), for a fader or
/// knob that moves: one card instead of the whole mixer.
pub fn strip_only(c: &mut Canvas, v: &View, idx: usize) {
    let solo = (0..IN).any(|c| v.s.flags(c) & SOLO != 0);
    strip(&mut P { c, v }, &mut Vec::new(), idx, None, solo);
}

/// The area strip `c` owns: its card and half the gap each side.
pub fn strip_rect(c: usize) -> Rect {
    (card_x(c) - GAP / 2.0, TOP_Y - 4.0, CW + GAP, CH + 8.0)
}

fn strip(p: &mut P, hits: &mut Vec<(Rect, Hit)>, c: usize, drop: Option<usize>, solo: bool) {
    let v = p.v;
    let (t, m, sh, s) = (v.t, v.m, v.s, v.scale);
    let hover = |h: Hit| v.hover == Some(h) && v.drag.is_none();
    let (x, y, f) = (card_x(c), TOP_Y, sh.flags(c));
    let card = (x, y, CW, CH);
    // No card: strips stand on the glass, set apart by space. A faint tint
    // follows the pointer.
    if v.hover.is_some_and(|h| strip_of(h) == Some(c)) && v.drag.is_none() {
        p.rect(card, Rgba::hex(t.text, aosglass::HOVER * 0.5));
    }
    if drop == Some(c) {
        p.glow(card, 14.0, Rgba::hex(t.accent, 0.45));
        p.rect(card, Rgba::hex(t.accent, 0.12));
    }
    p.text(x + 12.0, y + 22.0, 14.0, NAMES[c], Rgba::hex(t.text, 1.0));
    // Device picker (hardware strips and buses).
    let dev = dev_slot(c).is_some();
    let sub_col = if dev && hover(Hit::Device(c)) {
        t.accent
    } else {
        t.dim
    };
    let sub = p.fit(10.5, &m.sub[c], CW - 24.0 - if dev { 9.0 } else { 0.0 });
    p.text(x + 12.0, y + 40.0, 10.5, &sub, Rgba::hex(sub_col, 1.0));
    if dev {
        let ax = x + 16.0 + p.width(10.5, &sub);
        for (a, b) in [((0.0, -1.5), (3.0, 1.5)), ((3.0, 1.5), (6.0, -1.5))] {
            p.c.line(
                ((ax + a.0) * s, (y + 40.0 + a.1) * s),
                ((ax + b.0) * s, (y + 40.0 + b.1) * s),
                0.7 * s,
                Rgba::hex(sub_col, 1.0),
            );
        }
        hits.push(((x + 6.0, y + 30.0, CW - 12.0, 20.0), Hit::Device(c)));
    }
    if c == 0 {
        let r = (x + CW - 34.0, y + 13.0, 24.0, 18.0);
        p.button(
            r,
            "NR",
            f & DENOISE != 0,
            hover(Hit::Flag(0, DENOISE)),
            t.accent,
        );
        hits.push((r, Hit::Flag(0, DENOISE)));
    }

    // Knob rows: a bar filled from its zero point, value on hover.
    for (n, &(k, label)) in KNOBS.iter().enumerate() {
        if k == GATE && c >= IN {
            continue;
        }
        let ry = y + ROW + n as f32 * 20.0;
        let val = sh.get(c, k);
        let (lo, hi) = range(k);
        let (bx, bw) = (x + 44.0, CW - 54.0);
        let active = v.drag == Some(Drag::Knob(c, k)) || hover(Hit::Knob(c, k));
        let txt = if active {
            knob_text(k, val)
        } else {
            label.into()
        };
        let set = val != 0.0;
        p.text(
            x + 12.0,
            ry + 10.0,
            9.5,
            &txt,
            Rgba::hex(if set || active { t.text } else { t.dim }, 1.0),
        );
        // A small liquid-glass Slider: 32-unit track, frosted 132 x 68 thumb.
        let u = 4.0 / 32.0;
        p.rect((bx, ry + 8.0, bw, 4.0), Rgba::hex(t.text, 0.1));
        let z = bx + bw * (0f32.clamp(lo, hi) - lo) / (hi - lo);
        let at = bx + bw * (val - lo) / (hi - lo);
        p.grad((z.min(at), ry + 8.0, (at - z).abs(), 4.0), false);
        let held = if v.kpress.0 == Some((c, k)) {
            v.kpress.1
        } else {
            0.0
        };
        let press = held.max(if active { 0.15 } else { 0.0 });
        let mut l = aosglass::pressed(
            press,
            (132.0, 68.0),
            (245.0, 120.0),
            aosglass::REST_FROST,
            &aosglass::SLIDER,
        );
        // The thumb stays on the track: its middle runs half a thumb in from each end.
        let hw = 66.0 * u;
        let f = (val - lo) / (hi - lo);
        (l.x, l.y) = ((bx + hw + (bw - 2.0 * hw) * f) / u, (ry + 10.0) / u);
        let (cw, ch) = (p.c.w, p.c.h);
        aosglass::lens(p.c.buf, cw, ch, u * s, &l, t.bg);
        hits.push(((x + 6.0, ry, CW - 12.0, 20.0), Hit::Knob(c, k)));
    }

    // Fader: track, fill up to the cap, cap; 0 dB tick stands out.
    let (ft, fb) = (y + FT, y + FB);
    let tx = x + 36.0;
    let g = sh.get(c, GAIN);
    let ky = fb - (g - FLOOR) / (TOP - FLOOR) * (fb - ft);
    let muted = f & MUTE != 0 || (c < IN && solo && f & SOLO == 0);
    let active = v.drag == Some(Drag::Fader(c)) || hover(Hit::Fader(c));
    // The liquid-glass kit's Slider, upright and square: a 32-unit track, a frosted
    // 132 x 68 thumb that swells into a clear 245 x 120 lens while held.
    let u = 34.0 / 132.0;
    let tw = 32.0 * u;
    p.rect((tx - tw / 2.0, ft, tw, fb - ft), Rgba::hex(t.text, 0.1));
    let fill = (tx - tw / 2.0, ky, tw, fb - ky);
    if muted {
        p.rect(fill, Rgba::hex(t.dim, 0.5));
    } else {
        p.grad(fill, true);
    }
    // One mark: 0 dB.
    let zy = fb - (0.0 - FLOOR) / (TOP - FLOOR) * (fb - ft);
    p.rect((tx - 18.0, zy - 0.5, 8.0, 1.0), Rgba::hex(t.text, 0.4));
    let press = v.press[c].max(if active { 0.15 } else { 0.0 });
    let mut l = aosglass::pressed(
        press,
        (132.0, 68.0),
        (245.0, 120.0),
        aosglass::REST_FROST,
        &aosglass::SLIDER,
    );
    (l.x, l.y) = (tx / u, ky / u);
    let (cw, ch) = (p.c.w, p.c.h);
    aosglass::lens(p.c.buf, cw, ch, u * s, &l, t.bg);
    hits.push((
        (x + 6.0, ft - 10.0, CW - 34.0, fb - ft + 20.0),
        Hit::Fader(c),
    ));
    let db = if f & MUTE != 0 {
        "Muted".to_owned()
    } else if g <= FLOOR {
        "-inf dB".to_owned()
    } else {
        format!("{g:+.1} dB")
    };
    p.centre(
        x + CW / 2.0,
        y + 414.0,
        12.0,
        &db,
        Rgba::hex(if f & MUTE != 0 { t.red } else { t.text }, 1.0),
    );

    // Inputs: the bus matrix. Buses: the recorder.
    let bw = (CW - 24.0 - 8.0) / 3.0;
    if c < IN {
        for b in 0..BUS {
            let r = (
                x + 12.0 + (b % 3) as f32 * (bw + 4.0),
                y + 430.0 + (b / 3) as f32 * 24.0,
                bw,
                20.0,
            );
            let col = if b < 3 { t.accent } else { t.green };
            p.button(
                r,
                NAMES[IN + b],
                f & route(b) != 0,
                hover(Hit::Route(c, b)),
                col,
            );
            hits.push((r, Hit::Route(c, b)));
        }
    } else {
        let r = (x + 12.0, y + 430.0, CW - 24.0, 20.0);
        let on = v.rec[c - IN];
        p.button(r, "Rec", on, hover(Hit::Rec(c - IN)), t.red);
        hits.push((r, Hit::Rec(c - IN)));
    }
    let flags: &[(u32, &str, u32)] = if c < IN {
        &[
            (MONO, "Mono", t.accent),
            (SOLO, "Solo", t.yellow),
            (MUTE, "Mute", t.red),
        ]
    } else {
        &[(MONO, "Mono", t.accent), (MUTE, "Mute", t.red)]
    };
    let w = (CW - 24.0 - 4.0 * (flags.len() - 1) as f32) / flags.len() as f32;
    for (n, &(fl, label, col)) in flags.iter().enumerate() {
        let r = (x + 12.0 + n as f32 * (w + 4.0), y + 480.0, w, 20.0);
        p.button(r, label, f & fl != 0, hover(Hit::Flag(c, fl)), col);
        hits.push((r, Hit::Flag(c, fl)));
    }
    hits.push((card, Hit::Card(c)));
}
