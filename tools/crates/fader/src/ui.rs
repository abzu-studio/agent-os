//! Layout, painting and hit testing, in layout units (times `scale` when
//! drawn). The mixer fills its whole window: strips widen with it and faders
//! lengthen with its height (`Geo`).

use ab_glyph::FontVec;
use fader::mix::*;

use crate::draw::{Canvas, Rgba, text_width};
use crate::theme::Theme;
use fader::pa::{Model, dev_slot};

const PAD: f32 = 24.0;
/// The narrowest strip and shortest card the layout keeps.
const CW: f32 = 96.0;
const CH: f32 = 510.0;
/// Two rows share the height, so their faders may start shorter (80 units, not
/// 196): a narrow tile then keeps its text large.
const CH2: f32 = 394.0;
const GAP: f32 = 8.0;
const TOP_Y: f32 = PAD + 58.0;
/// Where the fader starts in a card; it ends `BELOW` above the card's foot.
const FT: f32 = 198.0;
const BELOW: f32 = 116.0;
const ROW: f32 = 58.0;
const TRAY: f32 = 70.0;
/// Extra space between the four strip groups.
const GROUPS: [f32; 4] = [0.0, 20.0, 76.0, 96.0];
/// Between the inputs row and the outputs row, when there are two.
const ROW_GAP: f32 = 40.0;

/// The smallest size the mixer lays out at in one row, in layout units.
pub const W: f32 = width(N);
pub const H: f32 = height(1);

/// Smallest width of a row of `n` strips (one or two groups' gaps).
const fn width(n: usize) -> f32 {
    2.0 * PAD + n as f32 * CW + (n - 1) as f32 * GAP + GROUPS[n / 3 - 1]
}

/// Smallest height with `rows` rows of cards.
const fn height(rows: usize) -> f32 {
    let ch = if rows > 1 { CH2 } else { CH };
    TOP_Y + rows as f32 * ch + (rows - 1) as f32 * ROW_GAP + 14.0 + TRAY + PAD
}

/// The layout for a window: strips share its width and cards its height. A
/// narrow window gets two rows (inputs over outputs) when that keeps the
/// text larger.
#[derive(Clone, Copy)]
pub struct Geo {
    pub w: f32,
    cw: f32,
    ch: f32,
    two: bool,
}

impl Geo {
    /// The layout for a `tw` x `th` window, and the zoom (pixels per layout
    /// unit) it is drawn at: as large as fits, up to `max`.
    pub fn fit(tw: f32, th: f32, max: f32) -> (Geo, f32) {
        let zoom = |rows: usize| (tw / width(N / rows)).min(th / height(rows));
        let two = zoom(2) > zoom(1);
        let z = zoom(1 + two as usize).min(max);
        let (rows, per) = if two { (2, IN) } else { (1, N) };
        let (w, h) = ((tw / z).max(width(per)), (th / z).max(height(rows)));
        let geo = Geo {
            w,
            cw: CW + (w - width(per)) / per as f32,
            ch: if two { CH2 } else { CH } + (h - height(rows)) / rows as f32,
            two,
        };
        (geo, z)
    }

    /// Strips sit in four groups: hardware in, virtual in, hardware out,
    /// virtual out; with two rows the outputs start the second row.
    fn card_x(&self, c: usize) -> f32 {
        let (i, g) = if self.two && c >= IN {
            (c - IN, GROUPS[c / 3] - GROUPS[2])
        } else {
            (c, GROUPS[c / 3])
        };
        PAD + i as f32 * (self.cw + GAP) + g
    }

    /// The top of strip `c`'s card.
    fn card_y(&self, c: usize) -> f32 {
        TOP_Y + (self.two && c >= IN) as u8 as f32 * (self.ch + ROW_GAP)
    }

    /// Fader top and bottom, from the card's top.
    fn fader(&self) -> (f32, f32) {
        (FT, self.ch - BELOW)
    }
}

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
    /// Choice `i` in DEV slot `d`'s device list.
    Pick(usize, usize),
    Route(usize, usize),
    Flag(usize, u32),
    Rec(usize),
    Preset(usize),
    Latency,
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
    pub g: Geo,
    pub m: &'a Model,
    pub s: &'a Shared,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    pub hover: Option<Hit>,
    pub drag: Option<Drag>,
    /// The strip whose device list is open.
    pub menu: Option<usize>,
    pub rec: [bool; BUS],
    pub presets: [bool; 4],
    /// How pressed each fader's knob is (0 rest, 1 held).
    pub press: [f32; N],
    /// The knob row whose thumb was last held, and how pressed it is.
    pub kpress: (Option<(usize, usize)>, f32),
}

pub type Rect = (f32, f32, f32, f32);

impl Geo {
    /// Fader value (dB) for pointer height `y` on strip `c`.
    pub fn fader_value(&self, c: usize, y: f32) -> f32 {
        let (ft, fb) = self.fader();
        FLOOR + (TOP - FLOOR) * ((self.card_y(c) + fb - y) / (fb - ft)).clamp(0.0, 1.0)
    }

    /// Knob value for pointer x on strip `c`.
    pub fn knob_value(&self, c: usize, k: usize, x: f32) -> f32 {
        let (lo, hi) = range(k);
        // The knob's middle runs 8.25 px in from each end of the track.
        let x0 = self.card_x(c) + 44.0 + 8.25;
        lo + (hi - lo) * ((x - x0) / (self.cw - 54.0 - 16.5)).clamp(0.0, 1.0)
    }

    /// The virtual input (Game, Chat, Music) whose card is under (x, y).
    pub fn drop_strip(&self, x: f32, y: f32) -> Option<usize> {
        (3..IN).find(|&c| {
            (self.card_x(c)..self.card_x(c) + self.cw).contains(&x)
                && (self.card_y(c)..self.card_y(c) + self.ch).contains(&y)
        })
    }

    /// Meter rectangle (both channels).
    pub fn meter_rect(&self, c: usize) -> Rect {
        let (ft, fb) = self.fader();
        (
            self.card_x(c) + self.cw - 24.0,
            self.card_y(c) + ft,
            11.0,
            fb - ft,
        )
    }

    /// The area strip `c` owns: its card and half the gap each side.
    pub fn strip_rect(&self, c: usize) -> Rect {
        (
            self.card_x(c) - GAP / 2.0,
            self.card_y(c) - 4.0,
            self.cw + GAP,
            self.ch + 8.0,
        )
    }
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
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
    /// Lit meter segments over `r`: deep to bright, left to right or bottom to top.
    fn grad(&mut self, (x, y, w, h): Rect, up: bool) {
        let (s, t) = (self.v.scale, self.v.t);
        let ab = (Rgba::hex(t.deep, 1.0), Rgba::hex(t.accent, 1.0));
        let r = (x * s, y * s, w * s, h * s);
        self.c.meter(r, 1.0, ab, ab.0, up, 3.0 * s, 2.0 * s);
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
    /// The kit's flat button: `tint` (colour, alpha), ticked under the pointer.
    fn slab(&mut self, r: Rect, hover: bool, tint: (u32, f32)) {
        let s = self.v.scale;
        let r = (r.0 * s, r.1 * s, r.2 * s, r.3 * s);
        self.c.slab(r, tint, hover, self.v.t);
    }
    /// A Slider's knob across the bar `r` at the value `(x, y)`, thicker while held.
    fn thumb(&mut self, press: f32, (x, y): (f32, f32), r: Rect, vertical: bool) {
        let (s, t) = (self.v.scale, self.v.t);
        let at = if vertical { y } else { x } * s;
        let r = (r.0 * s, r.1 * s, r.2 * s, r.3 * s);
        self.c
            .knob(r, at, vertical, press, s, Rgba::hex(t.text, 1.0));
    }
    /// A square button; `on` fills it with `col`.
    fn button(&mut self, r: Rect, label: &str, on: bool, hover: bool, col: u32) {
        // The label fits inside with room each side, shrinking if it must.
        let size = 12.0 * ((r.2 - 6.0) / self.width(12.0, label)).min(1.0);
        self.button_at(r, label, size, on, hover, col);
    }
    fn button_at(&mut self, r: Rect, label: &str, size: f32, on: bool, hover: bool, col: u32) {
        let t = self.v.t;
        // The kit's flat button. Minimal: off is just its label; it fills and
        // ticks under the pointer, and fills solid with `col` when on.
        if on {
            self.slab(r, hover, (col, 1.0));
        } else if hover {
            self.slab(r, true, (t.text, ink::SELECTED));
        }
        let fg = if on && col == t.accent {
            t.bg
        } else if on {
            t.dark
        } else if hover {
            t.text
        } else {
            t.dim
        };
        self.centre(
            r.0 + r.2 / 2.0,
            r.1 + r.3 / 2.0,
            size,
            label,
            Rgba::hex(fg, 1.0),
        );
    }
}

/// The window's ink, with nothing on it: cached, since it only changes with the size.
pub fn background(c: &mut Canvas, v: &View) {
    c.sheet(Rgba::hex(v.t.bg, 1.0), Rgba::hex(v.t.dim, 1.0), v.scale);
}

/// Everything on the panel, over `bg` (the panel from `background`), or over a
/// fresh background when there is none yet.
pub fn paint(c: &mut Canvas, v: &View, bg: Option<&[u8]>) -> Vec<(Rect, Hit)> {
    let (t, m, sh) = (v.t, v.m, v.s);
    let (mut hits, g) = (Vec::new(), v.g);
    match bg {
        Some(b) if b.len() == c.buf.len() => c.buf.copy_from_slice(b),
        _ => background(c, v),
    }
    let mut p = P { c, v };
    let hover = |h: Hit| v.hover == Some(h) && v.drag.is_none();

    // Header: the title, and the presets on the right. The engine state shows
    // only when something is wrong; Esc closes the mixer.
    let (x0, hy) = (PAD, PAD + 14.0);
    p.text(x0, hy, 15.0, "Fader", Rgba::hex(t.text, 1.0));
    if !m.virt.iter().all(Option::is_some) {
        let tw = p.width(15.0, "Fader");
        let off = "Engine off: systemctl --user start fader";
        p.text(x0 + tw + 12.0, hy + 1.0, 12.0, off, Rgba::hex(t.red, 1.0));
    }
    let px = g.w - PAD - 4.0 * 28.0 + 2.0;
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
    // Low latency, left of the presets: on, it fills with the accent.
    let r = (px - 14.0 - 64.0, hy - 13.0, 64.0, 26.0);
    p.button(r, "5 ms", v.s.low_latency(), hover(Hit::Latency), t.accent);
    hits.push((r, Hit::Latency));

    for (g, label) in ["Hardware in", "Virtual in", "Hardware out", "Virtual out"]
        .iter()
        .enumerate()
    {
        p.text(
            v.g.card_x(3 * g),
            v.g.card_y(3 * g) - 14.0,
            11.0,
            label,
            Rgba::hex(t.dim, 1.0),
        );
    }

    let drop = match v.drag {
        Some(Drag::App(_, x, y)) => g.drop_strip(x, y),
        _ => None,
    };
    let solo = (0..IN).any(|c| sh.flags(c) & SOLO != 0);
    for c in 0..N {
        strip(&mut p, &mut hits, c, drop, solo);
    }

    // Now playing tray: one chip per app, drag onto a virtual input to route it.
    let ty = g.card_y(N - 1) + g.ch + 14.0;
    let tray = (x0, ty, g.w - 2.0 * PAD, TRAY);
    let hint = match v.hover {
        Some(Hit::Preset(i)) => format!(
            "Preset {}  ·  click to load, right-click to save the current mix",
            i + 1
        ),
        Some(Hit::Latency) => {
            "Low latency  ·  5 ms audio for every app instead of up to 21 ms; a little more CPU while sound plays".into()
        }
        Some(Hit::Rec(_)) => "Record  ·  saves this bus to ~/Music/fader as FLAC".into(),
        Some(Hit::Knob(..) | Hit::Fader(_)) => "Drag or scroll  ·  right-click resets".into(),
        Some(Hit::Device(_) | Hit::Pick(..)) => {
            "Device  ·  remembered by name, used again whenever it is there".into()
        }
        _ if m.apps.is_empty() => "Nothing playing".into(),
        _ => "Playing  ·  drag an app onto Game, Chat or Music, or here for A1's device".into(),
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
    if let Some(d) = v.menu.and_then(|c| dev_slot(c).map(|d| (c, d))) {
        hits.splice(0..0, menu(&mut p, d));
    }
    hits
}

/// The device list under strip `c`'s device line: Default or None, then
/// every device; the current pick is marked. Hits for each row.
fn menu(p: &mut P, (c, d): (usize, usize)) -> Vec<(Rect, Hit)> {
    let (v, t) = (p.v, p.v.t);
    let ch = v.m.choices(d);
    let w = ch
        .iter()
        .map(|x| p.width(12.0, &x.1))
        .fold(0.0, f32::max)
        .clamp(v.g.cw - 52.0, 240.0)
        + 40.0;
    let x = (v.g.card_x(c) + 6.0).min(v.g.w - PAD - w);
    let y = v.g.card_y(c) + 52.0;
    let r = (x, y, w, ch.len() as f32 * 26.0 + 8.0);
    p.glow((r.0, r.1 + 6.0, r.2, r.3), 20.0, Rgba::hex(0x000000, 0.5));
    // Solid over the strips below, ticked in the accent.
    p.rect(r, Rgba::hex(t.light, 1.0));
    let s = p.v.scale;
    p.c.ticks(
        (r.0 * s, r.1 * s, r.2 * s, r.3 * s),
        (8.0 * s).round(),
        s.round().max(1.0),
        Rgba::hex(t.accent, 1.0),
    );
    let mut hits = Vec::new();
    for (i, (pick, label)) in ch.iter().enumerate() {
        let row = (x + 4.0, y + 4.0 + i as f32 * 26.0, w - 8.0, 26.0);
        let hover = p.v.hover == Some(Hit::Pick(d, i));
        if hover {
            p.slab(row, true, (t.text, ink::SELECTED));
        }
        let on = *pick == v.m.pick[d];
        if on {
            p.rect(
                (row.0 + 9.0, row.1 + 9.0, 8.0, 8.0),
                Rgba::hex(t.accent, 1.0),
            );
        }
        let label = p.fit(12.0, label, w - 40.0);
        let col = if on || hover { t.text } else { t.dim };
        p.text(
            row.0 + 26.0,
            row.1 + 13.0,
            12.0,
            &label,
            Rgba::hex(col, 1.0),
        );
        hits.push((row, Hit::Pick(d, i)));
    }
    hits.push((r, Hit::Card(c)));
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
    // A chip, as the kit's button; the accent tints it under the pointer.
    p.slab(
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
pub fn meters(c: &mut Canvas, t: &Theme, g: &Geo, s: f32, peaks: &[[f32; 2]; N]) {
    for (i, pk) in peaks.iter().enumerate() {
        let (x, y, _, h) = g.meter_rect(i);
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

fn strip(p: &mut P, hits: &mut Vec<(Rect, Hit)>, c: usize, drop: Option<usize>, solo: bool) {
    let v = p.v;
    let (t, m, sh, s) = (v.t, v.m, v.s, v.scale);
    let hover = |h: Hit| v.hover == Some(h) && v.drag.is_none();
    let (g, f) = (v.g, sh.flags(c));
    let (x, y, cw, ch) = (g.card_x(c), g.card_y(c), g.cw, g.ch);
    let card = (x, y, cw, ch);
    // No card: strips stand on the ink, set apart by space. A faint tint
    // follows the pointer.
    if v.hover.is_some_and(|h| strip_of(h) == Some(c)) && v.drag.is_none() {
        p.rect(card, Rgba::hex(t.text, ink::HOVER * 0.5));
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
    let sub = p.fit(11.5, &m.sub[c], cw - 24.0 - if dev { 9.0 } else { 0.0 });
    p.text(x + 12.0, y + 40.0, 11.5, &sub, Rgba::hex(sub_col, 1.0));
    if dev {
        let ax = x + 16.0 + p.width(11.5, &sub);
        for (a, b) in [((0.0, -1.5), (3.0, 1.5)), ((3.0, 1.5), (6.0, -1.5))] {
            p.c.line(
                ((ax + a.0) * s, (y + 40.0 + a.1) * s),
                ((ax + b.0) * s, (y + 40.0 + b.1) * s),
                0.7 * s,
                Rgba::hex(sub_col, 1.0),
            );
        }
        hits.push(((x + 6.0, y + 30.0, cw - 12.0, 20.0), Hit::Device(c)));
    }
    if c == 0 {
        let r = (x + cw - 34.0, y + 13.0, 24.0, 18.0);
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
        let (bx, bw) = (x + 50.0, cw - 60.0);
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
            11.0,
            &txt,
            Rgba::hex(if set || active { t.text } else { t.dim }, 1.0),
        );
        // A minimal Slider: track and lit segments; a hairline knob on hover and hold.
        let bar = (bx, ry + 8.0, bw, 4.0);
        p.rect(bar, Rgba::hex(t.text, 0.1));
        let z = bx + bw * (0f32.clamp(lo, hi) - lo) / (hi - lo);
        let at = bx + bw * (val - lo) / (hi - lo);
        p.grad((z.min(at), ry + 8.0, (at - z).abs(), 4.0), false);
        if v.kpress.0 == Some((c, k)) {
            p.thumb(v.kpress.1, (at, 0.0), bar, false);
        }
        hits.push(((x + 6.0, ry, cw - 12.0, 20.0), Hit::Knob(c, k)));
    }

    // Fader: track, fill up to the cap, cap; 0 dB tick stands out.
    let (ft, fb) = g.fader();
    let (ft, fb) = (y + ft, y + fb);
    // The fader sits in the middle of the room left of the meter.
    let tx = x + (cw - 24.0) / 2.0;
    let g = sh.get(c, GAIN);
    let ky = fb - (g - FLOOR) / (TOP - FLOOR) * (fb - ft);
    let muted = f & MUTE != 0 || (c < IN && solo && f & SOLO == 0);
    // A minimal Slider, upright: track and lit segments; a hairline knob, thicker held.
    let tw = 8.0;
    let bar = (tx - tw / 2.0, ft, tw, fb - ft);
    let ab = if muted {
        (Rgba::hex(t.dim, 0.5), Rgba::hex(t.dim, 0.5))
    } else {
        (Rgba::hex(t.deep, 1.0), Rgba::hex(t.accent, 1.0))
    };
    let k = p.v.scale;
    let r = (bar.0 * k, bar.1 * k, bar.2 * k, bar.3 * k);
    let off = Rgba::hex(t.text, 0.08);
    p.c.meter(r, (fb - ky) / (fb - ft), ab, off, true, 3.0 * k, 2.0 * k);
    // One mark: 0 dB.
    let zy = fb - (0.0 - FLOOR) / (TOP - FLOOR) * (fb - ft);
    p.rect((tx - 18.0, zy - 0.5, 8.0, 1.0), Rgba::hex(t.text, 0.4));
    p.thumb(v.press[c], (0.0, ky), bar, true);
    hits.push((
        (x + 6.0, ft - 10.0, cw - 34.0, fb - ft + 20.0),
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
        x + cw / 2.0,
        y + ch - 96.0,
        12.0,
        &db,
        Rgba::hex(if f & MUTE != 0 { t.red } else { t.text }, 1.0),
    );

    // Inputs: the bus matrix. Buses: the recorder.
    let bw = (cw - 24.0 - 8.0) / 3.0;
    if c < IN {
        for b in 0..BUS {
            let r = (
                x + 12.0 + (b % 3) as f32 * (bw + 4.0),
                y + ch - 80.0 + (b / 3) as f32 * 24.0,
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
        let r = (x + 12.0, y + ch - 80.0, cw - 24.0, 20.0);
        let on = v.rec[c - IN];
        p.button(r, "Rec", on, hover(Hit::Rec(c - IN)), t.red);
        hits.push((r, Hit::Rec(c - IN)));
    }
    let flags: &[(u32, &str, u32)] = if c < IN {
        &[
            (MONO, "Mono", t.accent),
            (SOLO, "Solo", t.signal),
            (MUTE, "Mute", t.red),
        ]
    } else {
        &[(MONO, "Mono", t.accent), (MUTE, "Mute", t.red)]
    };
    let w = (cw - 24.0 - 4.0 * (flags.len() - 1) as f32) / flags.len() as f32;
    // One label size on every strip: the size that fits the inputs' three.
    let size = 12.0 * ((bw - 6.0) / p.width(12.0, "Mono")).min(1.0);
    for (n, &(fl, label, col)) in flags.iter().enumerate() {
        let r = (x + 12.0 + n as f32 * (w + 4.0), y + ch - 30.0, w, 20.0);
        p.button_at(r, label, size, f & fl != 0, hover(Hit::Flag(c, fl)), col);
        hits.push((r, Hit::Flag(c, fl)));
    }
    hits.push((card, Hit::Card(c)));
}
