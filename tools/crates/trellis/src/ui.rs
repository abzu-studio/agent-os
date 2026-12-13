//! Drawing the graph in the Instrument look: links as hairlines, nodes as dots, the
//! hovered node's neighbourhood lit in the accent and the rest dimmed, names fading
//! in as you zoom, corner ticks on the selection, and a few caps labels around.

use ab_glyph::FontVec;
use ink::draw::{Canvas, Rgba, caps_width, text_width};
use ink::theme::Theme;

use crate::graph::{Graph, Group, Kind};

pub type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Fit,
    Scan,
    Add,
}

const HINTS: [&str; 6] = [
    "click opens a folder",
    "double-click opens a file",
    "drag",
    "scroll zooms",
    "f fits",
    "right-click opens in its app",
];

/// `s` cut with an ellipsis to fit `max` px at `size`.
fn clip(font: &FontVec, size: f32, s: &str, max: f32) -> String {
    if text_width(font, size, s) <= max {
        return s.into();
    }
    let mut o: String = s.into();
    while !o.is_empty() && text_width(font, size, &format!("{o}…")) > max {
        o.pop();
    }
    o + "…"
}

pub const BUTTONS: [(Hit, &str); 3] = [
    (Hit::Fit, "fit"),
    (Hit::Scan, "scan network"),
    (Hit::Add, "add share"),
];

pub struct View<'a> {
    pub g: &'a Graph,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    /// Device pixels per logical pixel.
    pub unit: f32,
    /// The window in logical pixels.
    pub w: f32,
    pub h: f32,
    pub cam: (f32, f32),
    pub zoom: f32,
    pub sel: Option<usize>,
    /// The node lit, and how lit (0..1, it fades).
    pub lit: Option<usize>,
    pub glow: f32,
    pub button: Option<Hit>,
    pub status: &'a str,
    pub jobs: &'a crate::src::Jobs,
}

impl View<'_> {
    /// A world point in logical pixels.
    pub fn screen(&self, p: (f32, f32)) -> (f32, f32) {
        (
            (p.0 - self.cam.0) * self.zoom + self.w / 2.0,
            (p.1 - self.cam.1) * self.zoom + self.h / 2.0,
        )
    }
}

/// A size in bytes, short.
pub fn bytes(b: u64) -> String {
    let (mut v, mut u) = (b as f64, 0);
    while v >= 1000.0 && u < 4 {
        v /= 1000.0;
        u += 1;
    }
    let unit = ["B", "KB", "MB", "GB", "TB"][u];
    if u == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {unit}")
    }
}

/// Paint `v`; the buttons and where they are (logical pixels).
pub fn paint(c: &mut Canvas, v: &View) -> Vec<(Rect, Hit)> {
    let (t, u, g) = (v.t, v.unit, &v.g);
    let rgba = Rgba::hex;
    c.clear(rgba(t.bg, 1.0));
    c.grid(
        (0.0, 0.0, c.w as f32, c.h as f32),
        48.0 * u,
        u.round().max(1.0),
        rgba(t.fg, 0.035),
    );

    let px = |p: (f32, f32)| {
        let s = v.screen(p);
        (s.0 * u, s.1 * u)
    };
    let near = |i: usize| v.lit.is_some_and(|l| g.near(l, i));
    let dim = 1.0 - 0.8 * v.glow;
    let (cw, ch) = (c.w as f32, c.h as f32);
    let off = |a: (f32, f32), m: f32| a.0 < -m || a.1 < -m || a.0 > cw + m || a.1 > ch + m;

    // Links first, under the dots.
    let line = (u * 0.9).max(1.0);
    for (i, n) in g.n.iter().enumerate().skip(1) {
        let (a, b) = (px(g.n[n.parent].p), px(n.p));
        if off(a, 0.0) && off(b, 0.0) && (a.0 < 0.0) == (b.0 < 0.0) && (a.1 < 0.0) == (b.1 < 0.0) {
            continue;
        }
        let lit = v.lit.is_some_and(|l| l == i || l == n.parent);
        let col = if lit {
            rgba(t.accent, 0.35 + 0.55 * v.glow)
        } else {
            rgba(t.fg, 0.22 * dim)
        };
        c.hair(a, b, if lit { line * 1.6 } else { line }, col);
    }

    // Dots.
    let r_px = |i: usize| (g.radius(i) * v.zoom.powf(0.7) * u).max(1.6 * u);
    for (i, n) in g.n.iter().enumerate() {
        let p = px(n.p);
        let r = r_px(i);
        if off(p, r + 2.0) {
            continue;
        }
        let base = match n.kind {
            _ if n.err.is_some() => t.red,
            _ if !n.url.is_empty() && v.jobs.busy(&n.url) => t.signal,
            Kind::Root => t.text,
            Kind::Net => t.signal,
            Kind::Place | Kind::Dir => t.accent,
            Kind::More => t.dim,
            Kind::File => match n.group {
                Group::Media => t.signal,
                Group::Code => t.green,
                Group::Plain => t.dim,
            },
        };
        let closed = matches!(n.kind, Kind::Dir | Kind::Place) && !n.open;
        let mut a = if closed { 0.6 } else { 1.0 };
        if v.lit.is_some() && !near(i) {
            a *= dim.max(0.25);
        }
        let col = if v.lit == Some(i) { t.text } else { base };
        c.shape(
            (p.0 - r - 1.0, p.1 - r - 1.0, p.0 + r + 1.0, p.1 + r + 1.0),
            rgba(col, a),
            |x, y| (x - p.0).hypot(y - p.1) - r,
        );
        if n.kind == Kind::More {
            // A hollow dot: more to show.
            let k = (r - 1.5 * u).max(0.5);
            c.shape(
                (p.0 - k, p.1 - k, p.0 + k, p.1 + k),
                rgba(t.bg, 1.0),
                |x, y| (x - p.0).hypot(y - p.1) - k,
            );
        }
        if v.sel == Some(i) {
            let s = r + 5.0 * u;
            c.ticks(
                (p.0 - s, p.1 - s, 2.0 * s, 2.0 * s),
                4.0 * u,
                u.round().max(1.0),
                rgba(t.accent, 1.0),
            );
        }
    }

    // Names: places always; folders, then files, as you zoom in; the lit ones always.
    let mut shown = 0;
    for (i, n) in g.n.iter().enumerate() {
        let fade = |at: f32, span: f32| ((v.zoom - at) / span).clamp(0.0, 1.0);
        let mut a = match n.kind {
            Kind::Root | Kind::Net | Kind::Place => 1.0,
            Kind::Dir | Kind::More => fade(0.55, 0.35),
            Kind::File => fade(1.05, 0.45),
        };
        if v.lit.is_some() {
            a = if near(i) { 1.0 } else { a * dim };
        }
        let p = px(n.p);
        if a < 0.05 || off(p, 200.0 * u) || shown > 400 {
            continue;
        }
        shown += 1;
        let size = 11.0 * u * v.zoom.sqrt().clamp(0.9, 1.4);
        let name: String = n.name.chars().take(40).collect();
        let tw = text_width(v.font, size, &name);
        let col = if v.lit == Some(i) || v.sel == Some(i) {
            t.text
        } else {
            t.fg
        };
        c.text(
            v.font,
            size,
            p.0 - tw / 2.0,
            p.1 + r_px(i) + size * 0.95,
            &name,
            rgba(col, a),
        );
    }

    // Buttons, top right; where they start bounds the header.
    let cap = 11.0 * u;
    let mut hits = Vec::new();
    let (bh, pad) = (28.0, 12.0);
    let mut x = v.w - 20.0;
    for (h, label) in BUTTONS.iter().rev() {
        let bw = caps_width(v.font, cap, label) / u + 2.0 * pad;
        x -= bw;
        let r = (x, 12.0, bw, bh);
        let on = v.button == Some(*h);
        let busy = *h == Hit::Scan && v.jobs.finding();
        let fill = if busy {
            (t.accent, 1.0)
        } else {
            (t.fg, if on { 0.12 } else { 0.06 })
        };
        c.slab((r.0 * u, r.1 * u, r.2 * u, r.3 * u), fill, on, t);
        let tc = if busy { t.bg } else { t.text };
        c.caps(
            v.font,
            cap,
            (x + pad) * u,
            (12.0 + bh / 2.0) * u,
            label,
            rgba(tc, 1.0),
        );
        hits.push((r, *h));
        x -= 6.0;
    }

    // The instrument's labels: beside the buttons when there is room, else under them.
    let x0 = 20.0;
    let room = (x - 14.0 - x0) * u;
    let title = caps_width(v.font, cap, "trellis");
    let files = g.n.iter().filter(|n| n.kind == Kind::File).count();
    let dirs =
        g.n.iter()
            .filter(|n| matches!(n.kind, Kind::Dir | Kind::Place))
            .count();
    let count = format!("{dirs} folders · {files} files");
    let gap = 14.0 * u;
    let wide = title + gap + caps_width(v.font, cap, &count) <= room;
    let y0 = if title <= room {
        26.0
    } else {
        26.0 + bh + 10.0
    };
    c.caps(v.font, cap, x0 * u, y0 * u, "trellis", rgba(t.accent, 1.0));
    if wide || title > room {
        c.caps(
            v.font,
            cap,
            x0 * u + title + gap,
            y0 * u,
            &count,
            rgba(t.dim, 1.0),
        );
    }
    let line = (v.w - 2.0 * x0) * u;
    if let Some(i) = v.lit.or(v.sel) {
        let n = &g.n[i];
        let what = match n.kind {
            Kind::File => format!("{}   {}", n.url, bytes(n.size)),
            Kind::Root => "This machine".into(),
            Kind::Net => "The network: shares found nearby and saved".into(),
            Kind::More => format!("{}: show the next ones", n.name),
            _ => n.url.clone(),
        };
        let s = 13.0 * u;
        c.text(
            v.font,
            s,
            x0 * u,
            (y0 + 24.0) * u,
            &clip(v.font, s, &what, line),
            rgba(t.text, 1.0),
        );
        if let Some(e) = &n.err {
            let s = 12.0 * u;
            c.text(
                v.font,
                s,
                x0 * u,
                (y0 + 44.0) * u,
                &clip(v.font, s, e, line),
                rgba(t.red, 1.0),
            );
        }
    }
    if !v.status.is_empty() {
        let s = 12.0 * u;
        c.text(
            v.font,
            s,
            x0 * u,
            ch - 52.0 * u,
            &clip(v.font, s, v.status, line),
            rgba(t.signal, 1.0),
        );
    }
    // The hints, as many as fit.
    let hs = 9.5 * u;
    let mut hint = String::new();
    for h in HINTS {
        let next = if hint.is_empty() {
            h.to_string()
        } else {
            format!("{hint} · {h}")
        };
        if caps_width(v.font, hs, &next) > line {
            break;
        }
        hint = next;
    }
    c.caps(v.font, hs, x0 * u, ch - 24.0 * u, &hint, rgba(t.dim, 0.8));
    hits
}
