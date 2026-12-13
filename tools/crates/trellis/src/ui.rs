//! Drawing the graph in the Instrument look: links as hairlines, nodes as dots, the
//! hovered node's neighbourhood lit in the accent and the rest dimmed, names fading
//! in as you zoom, corner ticks on the selection, and a few caps labels around.

use ab_glyph::FontVec;
use ink::draw::{Canvas, Rgba, caps_width, text_width};
use ink::theme::Theme;

use crate::cfg::{Cfg, FLAGS, Flag, KNOBS, Knob};
use crate::graph::{Graph, Group, Kind};

pub type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Fit,
    Scan,
    Add,
    /// The settings panel's button, and the panel itself (a click there stays there).
    Panel,
    Sheet,
    Search,
    Flag(Flag),
    Knob(Knob),
    Animate,
}

/// The settings panel's width, and a slider track's inset from its row.
pub const PANEL: f32 = 280.0;
pub const INSET: f32 = 14.0;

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

pub const BUTTONS: [(Hit, &str); 4] = [
    (Hit::Panel, "settings"),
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
    pub cfg: &'a Cfg,
    /// The settings panel is open; its search field takes the keys.
    pub panel: bool,
    pub typing: bool,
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
    let cfg = v.cfg;
    let shows = |i: usize| cfg.shows(g, i);
    let groups = cfg.flag(Flag::Groups);

    // Links first, under the dots.
    let line = (u * 0.9 * cfg.scale(Knob::Link, 0.3, 4.0)).max(0.6);
    let arrows = cfg.flag(Flag::Arrows);
    let r_px = |i: usize| {
        (g.radius(i) * cfg.scale(Knob::Node, 0.3, 3.0) * v.zoom.powf(0.7) * u).max(1.6 * u)
    };
    for (i, n) in g.n.iter().enumerate().skip(1) {
        if !shows(i) {
            continue;
        }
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
        if arrows {
            // A head at the entry's end, pointing from the folder into it.
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy);
            if l > 1.0 {
                let (ux, uy) = (dx / l, dy / l);
                let tip = (b.0 - ux * (r_px(i) + 1.0), b.1 - uy * (r_px(i) + 1.0));
                let k = 3.0 * u + line * 2.0;
                let back = (tip.0 - ux * k * 1.6, tip.1 - uy * k * 1.6);
                c.poly(
                    &[
                        tip,
                        (back.0 - uy * k, back.1 + ux * k),
                        (back.0 + uy * k, back.1 - ux * k),
                    ],
                    col,
                );
            }
        }
    }

    // Dots.
    for (i, n) in g.n.iter().enumerate() {
        if !shows(i) {
            continue;
        }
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
            Kind::More => t.dim,
            // Without groups every node is the same quiet grey, as in a notes graph.
            _ if !groups => t.fg,
            Kind::Place | Kind::Dir => t.accent,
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
        let col = if v.lit == Some(i) { t.accent } else { base };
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
    // The text fade threshold: the zoom where files' names appear (folders' sooner).
    let at = 0.25 + 1.6 * cfg.get(Knob::Fade);
    for (i, n) in g.n.iter().enumerate() {
        if !shows(i) {
            continue;
        }
        let fade = |at: f32, span: f32| ((v.zoom - at) / span).clamp(0.0, 1.0);
        let mut a = match n.kind {
            Kind::Root | Kind::Net | Kind::Place => 1.0,
            Kind::Dir | Kind::More => fade(at - 0.5, 0.35),
            Kind::File => fade(at, 0.45),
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
        let busy = (*h == Hit::Scan && v.jobs.finding()) || (*h == Hit::Panel && v.panel);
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
    if v.panel {
        panel(c, v, &mut hits);
    }
    hits
}

/// The settings panel under the buttons, right: filters, groups, display, forces.
fn panel(c: &mut Canvas, v: &View, hits: &mut Vec<(Rect, Hit)>) {
    let (t, u, cfg) = (v.t, v.unit, v.cfg);
    let rgba = Rgba::hex;
    let x = v.w - 20.0 - PANEL;
    let y0 = 52.0;
    let h = (v.h - y0 - 12.0).min(600.0);
    let r = |x: f32, y: f32, w: f32, h: f32| (x * u, y * u, w * u, h * u);
    let (rx, ry, rw, rh) = r(x, y0, PANEL, h);
    c.solid(rx, ry, rw, rh, rgba(t.dark, 1.0));
    c.ticks(
        (rx, ry, rw, rh),
        8.0 * u,
        u.round().max(1.0),
        rgba(t.fg, 0.5),
    );
    hits.push(((x, y0, PANEL, h), Hit::Sheet));
    let (cap, lab) = (10.5 * u, 12.0 * u);
    let mut y = y0 + 14.0;
    let head = |c: &mut Canvas, y: &mut f32, s: &str| {
        c.caps(
            v.font,
            cap,
            (x + INSET) * u,
            (*y + 8.0) * u,
            s,
            rgba(t.accent, 1.0),
        );
        *y += 24.0;
    };
    let w = PANEL - 2.0 * INSET;
    head(c, &mut y, "filters");
    // The search field: what's typed, a caret while it takes the keys.
    let f = (x + INSET, y, w, 30.0);
    let on = v.button == Some(Hit::Search) || v.typing;
    c.slab(r(f.0, f.1, f.2, f.3), (t.bg, 1.0), on, t);
    let (txt, col) = if cfg.search.is_empty() && !v.typing {
        ("search files…".to_string(), t.dim)
    } else {
        (
            format!("{}{}", cfg.search, if v.typing { "_" } else { "" }),
            t.text,
        )
    };
    c.text(
        v.font,
        lab,
        (f.0 + 10.0) * u,
        (f.1 + 15.0) * u,
        &clip(v.font, lab, &txt, (w - 20.0) * u),
        rgba(col, 1.0),
    );
    hits.push((f, Hit::Search));
    y += 40.0;
    let toggle = |c: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, y: &mut f32, fl: Flag| {
        let label = FLAGS[fl as usize].2;
        let row = (x + INSET, *y, w, 28.0);
        let hov = v.button == Some(Hit::Flag(fl));
        c.text(
            v.font,
            lab,
            row.0 * u,
            (row.1 + 14.0) * u,
            label,
            rgba(if hov { t.text } else { t.fg }, 1.0),
        );
        let tw = 64.0;
        c.toggle(
            v.font,
            r(row.0 + w - tw, row.1 + 4.0, tw, 20.0),
            cfg.flag(fl),
            rgba(t.fg, 0.08),
            rgba(t.accent, 1.0),
            rgba(t.bg, 1.0),
            rgba(t.dim, 1.0),
        );
        hits.push((row, Hit::Flag(fl)));
        *y += 32.0;
    };
    let slider = |c: &mut Canvas, hits: &mut Vec<(Rect, Hit)>, y: &mut f32, k: Knob| {
        let row = (x, *y, PANEL, 38.0);
        let hov = v.button == Some(Hit::Knob(k));
        c.text(
            v.font,
            lab,
            (x + INSET) * u,
            (*y + 9.0) * u,
            KNOBS[k as usize].2,
            rgba(if hov { t.text } else { t.fg }, 1.0),
        );
        let (tx, ty) = (x + INSET, *y + 24.0);
        c.solid(tx * u, ty * u, w * u, 4.0 * u, rgba(t.fg, 0.12));
        let at = w * cfg.get(k);
        c.solid(tx * u, ty * u, at * u, 4.0 * u, rgba(t.accent, 1.0));
        c.knob(
            r(tx, ty, w, 4.0),
            (tx + at) * u,
            false,
            hov as u8 as f32,
            u,
            rgba(t.text, 1.0),
        );
        hits.push((row, Hit::Knob(k)));
        *y += 42.0;
    };
    toggle(c, hits, &mut y, Flag::Files);
    y += 6.0;
    head(c, &mut y, "groups");
    toggle(c, hits, &mut y, Flag::Groups);
    y += 6.0;
    head(c, &mut y, "display");
    toggle(c, hits, &mut y, Flag::Arrows);
    for k in [Knob::Fade, Knob::Node, Knob::Link] {
        slider(c, hits, &mut y, k);
    }
    let a = (x + INSET, y, w, 30.0);
    c.slab(
        r(a.0, a.1, a.2, a.3),
        (t.fg, 0.08),
        v.button == Some(Hit::Animate),
        t,
    );
    c.caps(
        v.font,
        cap,
        (a.0 + 10.0) * u,
        (a.1 + 15.0) * u,
        "animate",
        rgba(t.text, 1.0),
    );
    hits.push((a, Hit::Animate));
    y += 42.0;
    head(c, &mut y, "forces");
    for k in [Knob::Center, Knob::Repel, Knob::Pull, Knob::Dist] {
        slider(c, hits, &mut y, k);
    }
}
