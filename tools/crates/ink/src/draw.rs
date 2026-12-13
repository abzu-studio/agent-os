//! Tiny software renderer shared by every panel: anti-aliased shapes from
//! signed distance functions, plus glyphs from ab_glyph. Draws straight into
//! the wl_shm buffer (ARGB8888, premultiplied, little endian = B G R A in memory).
//!
//! Every shape is evaluated only inside its bounding box, so a full redraw
//! of a 3440x34 bar touches the whole buffer once for the background and a
//! few hundred pixels per icon.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};

#[derive(Clone, Copy)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub const fn hex(rgb: u32, a: f32) -> Self {
        Rgba(
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
            a,
        )
    }
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u8],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    /// A flat panel: `tint` written straight into the buffer (no blend), so draw it
    /// first. Every row is one colour, so a full-window panel costs about a memset.
    pub fn panel(&mut self, x: usize, y: usize, w: usize, h: usize, tint: Rgba) {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x >= x1 {
            return;
        }
        let px = premul(tint, 1.0);
        let stride = self.w;
        let rows = self.buf.as_chunks_mut::<4>().0;
        for py in y..y1 {
            rows[py * stride + x..py * stride + x1].fill(px);
        }
    }

    /// Square corner ticks around `(x, y, w, h)`: an L of `len` at each corner, `th`
    /// thick. The kit draws these where other kits draw a border.
    pub fn ticks(&mut self, (x, y, w, h): (f32, f32, f32, f32), len: f32, th: f32, c: Rgba) {
        let (r, b) = (x + w - th, y + h - th);
        for (cx, cy, dx, dy) in [
            (x, y, 1.0, 1.0),
            (r, y, -1.0, 1.0),
            (x, b, 1.0, -1.0),
            (r, b, -1.0, -1.0),
        ] {
            let hx = if dx > 0.0 { cx } else { cx + th - len };
            let vy = if dy > 0.0 { cy } else { cy + th - len };
            self.solid(hx, cy, len, th, c);
            self.solid(cx, vy, th, len, c);
        }
    }

    /// A hairline grid every `step` px over `(x, y, w, h)`, aligned to the canvas
    /// origin so neighbouring surfaces line up.
    pub fn grid(&mut self, (x, y, w, h): (f32, f32, f32, f32), step: f32, th: f32, c: Rgba) {
        let mut gx = (x / step).ceil() * step;
        while gx < x + w {
            self.solid(gx, y, th, h, c);
            gx += step;
        }
        let mut gy = (y / step).ceil() * step;
        while gy < y + h {
            self.solid(x, gy, w, th, c);
            gy += step;
        }
    }

    /// A pixel-snapped rect, no anti-aliasing: for ticks, meters and hairlines.
    pub fn solid(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let (x0, x1) = snap(x, w, self.w);
        let (y0, y1) = snap(y, h, self.h);
        if x0 >= x1 || y0 >= y1 || c.3 <= 0.0 {
            return;
        }
        // Opaque: whole rows at once. Translucent: one premultiplied source,
        // integer src-over per pixel.
        if c.3 >= 1.0 {
            return self.panel(x0, y0, x1 - x0, y1 - y0, c);
        }
        let src = premul(c, 1.0);
        let inv = 255 - src[3] as u16;
        let stride = self.w;
        let px = self.buf.as_chunks_mut::<4>().0;
        for py in y0..y1 {
            for d in &mut px[py * stride + x0..py * stride + x1] {
                for k in 0..4 {
                    d[k] = src[k].saturating_add(((d[k] as u16 * inv + 127) / 255) as u8);
                }
            }
        }
    }

    /// A segmented meter over `(x, y, w, h)`: segments `seg` px long with `gap` px
    /// between, lit up to `frac` with the colour running from `ab.0` to `ab.1` (left to
    /// right, or bottom to top when `up`), unlit ones in `off`.
    #[allow(clippy::too_many_arguments)]
    pub fn meter(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        frac: f32,
        ab: (Rgba, Rgba),
        off: Rgba,
        up: bool,
        seg: f32,
        gap: f32,
    ) {
        let len = if up { h } else { w };
        let pitch = (seg + gap).max(1.0);
        let n = ((len + gap) / pitch).floor().max(1.0) as usize;
        let lit = frac.clamp(0.0, 1.0) * len;
        for i in 0..n {
            let at = i as f32 * pitch;
            let k = if n > 1 {
                i as f32 / (n - 1) as f32
            } else {
                1.0
            };
            let m = |p: f32, q: f32| p + (q - p) * k;
            let (a, b) = ab;
            let c = if at + seg * 0.5 <= lit {
                Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3))
            } else {
                off
            };
            if up {
                self.solid(x, y + h - at - seg, w, seg, c);
            } else {
                self.solid(x + at, y, seg, h, c);
            }
        }
    }

    /// An agent's scope trace across `(x, y, w, h)` ([`crate::Trace`]), `th` px thick.
    /// `phase` (0..1) scrolls it: step it to animate, or leave it for a still frame.
    #[allow(clippy::too_many_arguments)]
    pub fn trace(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        kind: crate::Trace,
        phase: f32,
        th: f32,
        c: Rgba,
    ) {
        use crate::Trace::*;
        let mid = y + h / 2.0;
        let amp = h / 2.0 - th;
        // One period in px; the pattern is a function of the position in it (0..1).
        let period = (h * 3.0).max(12.0);
        let wave = |u: f32| -> f32 {
            match kind {
                Run => {
                    // A heartbeat: flat, then a sharp up-down-up spike.
                    let b = [
                        (0.55, 0.0),
                        (0.6, -0.8),
                        (0.65, 1.0),
                        (0.7, -0.45),
                        (0.75, 0.0),
                    ];
                    let mut p = (0.0, 0.0);
                    for q in b {
                        if u < q.0 {
                            return if u <= p.0 {
                                p.1
                            } else {
                                p.1 + (q.1 - p.1) * (u - p.0) / (q.0 - p.0)
                            };
                        }
                        p = q;
                    }
                    0.0
                }
                Think => (u * std::f32::consts::TAU).sin() * 0.6,
                Wait => {
                    if u < 0.5 {
                        -0.6
                    } else {
                        0.0
                    }
                }
                Fail | Flat => 0.0,
            }
        };
        // Twenty segments a period still hit every corner of the heartbeat.
        let step = (period / 20.0).max(th).max(1.0);
        let mut prev: Option<(f32, f32)> = None;
        let mut px = x;
        while px <= x + w {
            let u = ((px - x) / period + phase).rem_euclid(1.0);
            let mut v = wave(u);
            if kind == Fail {
                let k = ((px - x) / w - 0.4) * 24.0;
                if k.abs() < 1.0 {
                    v = -(1.0 - k.abs()) * if k < 0.0 { 1.0 } else { -0.7 };
                }
            }
            let p = (px, mid + v * amp);
            if let Some(q) = prev {
                self.line(q, p, th / 2.0, c);
            }
            prev = Some(p);
            px += step;
        }
    }

    /// [`Canvas::trace`] at `phase + at` that can move: it keeps the pixels under it, so
    /// [`LiveTrace::step`] draws it again at a new `at` without painting the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn live_trace(
        &mut self,
        r: (f32, f32, f32, f32),
        kind: crate::Trace,
        phase: f32,
        th: f32,
        c: Rgba,
        at: f32,
    ) -> LiveTrace {
        let pad = th + 2.0;
        let x0 = (r.0 - pad).max(0.0) as usize;
        let y0 = (r.1 - pad).max(0.0) as usize;
        let x1 = ((r.0 + r.2 + pad).ceil() as usize).clamp(x0, self.w);
        let y1 = ((r.1 + r.3 + pad).ceil() as usize).clamp(y0, self.h);
        let rows = self.buf.as_chunks::<4>().0;
        let under = (y0..y1)
            .flat_map(|py| &rows[py * self.w + x0..py * self.w + x1])
            .copied()
            .collect();
        self.trace(r, kind, phase + at, th, c);
        LiveTrace {
            px: (x0, y0, x1 - x0, y1 - y0),
            under,
            r,
            kind,
            phase,
            th,
            c,
        }
    }

    /// A flat button over `(x, y, w, h)`: `fill`, lightened by `hover` (0..1), with
    /// `tick` corner marks when given (the hovered or focused one).
    pub fn button(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        fill: Rgba,
        hover: f32,
        tick: Option<Rgba>,
    ) {
        self.solid(x, y, w, h, fill);
        if hover > 0.0 {
            self.solid(x, y, w, h, Rgba(1.0, 1.0, 1.0, 0.05 * hover));
        }
        if let Some(t) = tick {
            let k = (h * 0.22).round().max(3.0);
            self.ticks((x, y, w, h), k, (h / 24.0).round().max(1.0), t);
        }
    }

    /// The kit's flat button in theme colours: `fill` (colour, alpha), ticked when
    /// `hover` (under the pointer or the keyboard's focus). On an opaque fill, such as
    /// a chosen chip in the accent, the ticks take the background colour so focus
    /// still shows there.
    pub fn slab(
        &mut self,
        r: (f32, f32, f32, f32),
        fill: (u32, f32),
        hover: bool,
        t: &crate::theme::Theme,
    ) {
        if fill.1 >= 0.5 && crate::reader::recording() {
            crate::reader::mark(r, crate::reader::Mark::Chosen);
        }
        let tick = if fill.1 >= 0.5 { t.bg } else { t.accent };
        let tick = hover.then(|| Rgba::hex(tick, 1.0));
        self.button(r, Rgba::hex(fill.0, fill.1), hover as u8 as f32, tick);
    }

    /// A whole window: flat `tint` over every pixel, square `tick` marks in its
    /// corners (`unit` = device pixels per logical pixel).
    pub fn sheet(&mut self, tint: Rgba, tick: Rgba, unit: f32) {
        let (w, h) = (self.w, self.h);
        self.panel(0, 0, w, h, tint);
        let th = unit.round().max(1.0);
        self.ticks(
            (0.0, 0.0, w as f32, h as f32),
            (10.0 * unit).round(),
            th,
            tick,
        );
    }

    /// The OFF/ON toggle over `(x, y, w, h)`: two cells in spaced capitals, the lit
    /// one solid `on_fill` with `on_text`, the other `off` text on `track`.
    #[allow(clippy::too_many_arguments)]
    pub fn toggle(
        &mut self,
        font: &FontVec,
        (x, y, w, h): (f32, f32, f32, f32),
        on: bool,
        track: Rgba,
        on_fill: Rgba,
        on_text: Rgba,
        off: Rgba,
    ) {
        if crate::reader::recording() {
            crate::reader::mark((x, y, w, h), crate::reader::Mark::Toggle(on));
        }
        self.solid(x, y, w, h, track);
        let half = (w / 2.0).round();
        let size = h * 0.5;
        for (i, label) in ["off", "on"].into_iter().enumerate() {
            let cx = x + half * i as f32;
            // The lit cell: solid accent for ON, a raised tint for OFF.
            let k = match (on == (i == 1), on) {
                (true, true) => {
                    self.solid(cx, y, half, h, on_fill);
                    on_text
                }
                (true, false) => {
                    self.solid(cx, y, half, h, Rgba(off.0, off.1, off.2, 0.18));
                    Rgba(off.0, off.1, off.2, 1.0)
                }
                _ => off,
            };
            let tw = caps_width(font, size, label);
            self.caps(font, size, cx + (half - tw) / 2.0, y + h / 2.0, label, k);
        }
    }

    /// A slider's knob: a hairline across the track `(x, y, w, h)` at `at` (px along it),
    /// overhanging by a third of the track's thickness, thicker while `press` (0..1).
    #[allow(clippy::too_many_arguments)]
    pub fn knob(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        at: f32,
        vertical: bool,
        press: f32,
        unit: f32,
        c: Rgba,
    ) {
        let th = (unit * (2.0 + press.clamp(0.0, 1.0))).round().max(1.0);
        if vertical {
            let o = (w / 3.0).round();
            self.solid(x - o, at - th / 2.0, w + 2.0 * o, th, c);
        } else {
            let o = (h / 3.0).round();
            self.solid(at - th / 2.0, y - o, th, h + 2.0 * o, c);
        }
    }

    /// Text in spaced capitals (the kit's labels), left edge at `x`, centred on `cy`.
    /// Returns the width drawn.
    pub fn caps(&mut self, font: &FontVec, size: f32, x: f32, cy: f32, text: &str, c: Rgba) -> f32 {
        let up = text.to_uppercase();
        let tr = size * crate::TRACK;
        let mut pen = x;
        for ch in up.chars() {
            let s = ch.encode_utf8(&mut [0; 4]).to_owned();
            self.run(font, size, pen, cy, &s, c);
            pen += text_width(font, size, &s) + tr;
        }
        if crate::reader::recording() {
            crate::reader::note(x, cy - size / 2.0, pen - x - tr, size, text);
        }
        pen - x - tr
    }

    /// Overwrite every pixel with `c`.
    pub fn clear(&mut self, c: Rgba) {
        let px = premul(c, 1.0);
        self.buf.as_chunks_mut::<4>().0.fill(px);
    }

    /// Source-over blend of `c` at coverage `cov` (0..1).
    #[inline]
    pub fn blend(&mut self, x: usize, y: usize, c: Rgba, cov: f32) {
        let a = c.3 * cov;
        if a <= 0.0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.w + x) * 4;
        let d = &mut self.buf[i..i + 4];
        let inv = 1.0 - a;
        let src = [c.2 * a, c.1 * a, c.0 * a, a];
        for k in 0..4 {
            d[k] = (src[k] * 255.0 + d[k] as f32 * inv + 0.5).min(255.0) as u8;
        }
    }

    /// Copy an opaque `w`x`h` BGRA image to (x, y), clipped to the canvas.
    pub fn blit(&mut self, x: usize, y: usize, w: usize, img: &[u8]) {
        for (row, src) in img.chunks_exact(w * 4).enumerate() {
            let (y, n) = (y + row, w.min(self.w.saturating_sub(x)));
            if y >= self.h || n == 0 {
                break;
            }
            let i = (y * self.w + x) * 4;
            self.buf[i..i + n * 4].copy_from_slice(&src[..n * 4]);
        }
    }

    /// Fill the area where `sdf(x, y) < 0`, anti-aliased over one pixel.
    /// `bb` is the bounding box (x0, y0, x1, y1) in pixels.
    pub fn shape(&mut self, bb: (f32, f32, f32, f32), c: Rgba, sdf: impl Fn(f32, f32) -> f32) {
        let x0 = bb.0.floor().max(0.0) as usize;
        let y0 = bb.1.floor().max(0.0) as usize;
        let x1 = (bb.2.ceil().max(0.0) as usize).min(self.w);
        let y1 = (bb.3.ceil().max(0.0) as usize).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = sdf(x as f32 + 0.5, y as f32 + 0.5);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    /// A line segment with square caps (thickness = 2 * r).
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), r: f32, c: Rgba) {
        let bb = (
            a.0.min(b.0) - r - 1.0,
            a.1.min(b.1) - r - 1.0,
            a.0.max(b.0) + r + 1.0,
            a.1.max(b.1) + r + 1.0,
        );
        self.shape(bb, c, |x, y| sd_line(x, y, a, b, r));
    }

    /// An anti-aliased line `w` px wide, one pass along its long axis: it costs its own
    /// pixels, not its bounding box as [`Canvas::line`] does, so long diagonals stay
    /// cheap (graphs, plots). Clipped to the canvas.
    pub fn hair(&mut self, a: (f32, f32), b: (f32, f32), w: f32, c: Rgba) {
        let steep = (b.1 - a.1).abs() > (b.0 - a.0).abs();
        let (mut a, mut b) = if steep {
            ((a.1, a.0), (b.1, b.0))
        } else {
            (a, b)
        };
        if a.0 > b.0 {
            std::mem::swap(&mut a, &mut b);
        }
        let (major, minor) = if steep {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        };
        let g = (b.1 - a.1) / (b.0 - a.0).max(1e-6);
        let half = w * (1.0 + g * g).sqrt() / 2.0;
        let x0 = a.0.floor().max(0.0) as usize;
        let x1 = (b.0.ceil().max(0.0) as usize).min(major);
        for x in x0..x1 {
            // Coverage along the line's own length, for the end pixels.
            let along = (b.0.min(x as f32 + 1.0) - a.0.max(x as f32)).clamp(0.0, 1.0);
            let yc = a.1 + g * (x as f32 + 0.5 - a.0);
            let (lo, hi) = (yc - half, yc + half);
            let y1 = (hi.ceil().max(0.0) as usize).min(minor);
            for y in lo.floor().max(0.0) as usize..y1 {
                let cov = (hi.min(y as f32 + 1.0) - lo.max(y as f32)).clamp(0.0, 1.0) * along;
                if steep {
                    self.blend(y, x, c, cov);
                } else {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.shape((x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0), c, |px, py| {
            sd_box(px, py, x, y, w, h)
        });
    }

    /// A rect whose colour runs from `ab.0` to `ab.1`: left to right, or bottom to
    /// top when `up` (the accent gradient of active fills).
    pub fn grad(&mut self, x: f32, y: f32, w: f32, h: f32, ab: (Rgba, Rgba), up: bool) {
        let (a, b) = ab;
        let x0 = (x - 1.0).floor().max(0.0) as usize;
        let y0 = (y - 1.0).floor().max(0.0) as usize;
        let x1 = ((x + w + 1.0).ceil().max(0.0) as usize).min(self.w);
        let y1 = ((y + h + 1.0).ceil().max(0.0) as usize).min(self.h);
        for py in y0..y1 {
            let cy = py as f32 + 0.5;
            for px in x0..x1 {
                let cx = px as f32 + 0.5;
                let cov = (0.5 - sd_box(cx, cy, x, y, w, h)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let k = if up { (y + h - cy) / h } else { (cx - x) / w }.clamp(0.0, 1.0);
                    let m = |p: f32, q: f32| p + (q - p) * k;
                    let c = Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3));
                    self.blend(px, py, c, cov);
                }
            }
        }
    }

    /// Soft glow or shadow around a rect, fading out over `blur` pixels.
    pub fn glow(&mut self, x: f32, y: f32, w: f32, h: f32, blur: f32, c: Rgba) {
        let bb = (x - blur, y - blur, x + w + blur, y + h + blur);
        self.shape(bb, c, |px, py| sd_box(px, py, x, y, w, h) / blur - 0.5);
    }

    /// A filled convex polygon, points in either winding.
    pub fn poly(&mut self, p: &[(f32, f32)], c: Rgba) {
        let f =
            |g: fn(f32, f32) -> f32, k: fn(&(f32, f32)) -> f32| p.iter().map(k).fold(f32::NAN, g);
        let bb = (
            f(f32::min, |q| q.0) - 1.0,
            f(f32::min, |q| q.1) - 1.0,
            f(f32::max, |q| q.0) + 1.0,
            f(f32::max, |q| q.1) + 1.0,
        );
        let n = p.len();
        let sign = (0..n)
            .map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1)
            .sum::<f32>()
            .signum();
        self.shape(bb, c, |x, y| {
            (0..n)
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % n]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    // Signed distance to the edge's line, negative inside.
                    ((x - a.0) * dy - (y - a.1) * dx) / dx.hypot(dy).max(1e-6) * sign
                })
                .fold(f32::MIN, f32::max)
        });
    }

    /// Draw `text` with its left edge at `x` and vertically centred on `cy`.
    pub fn text(&mut self, font: &FontVec, size: f32, x: f32, cy: f32, text: &str, c: Rgba) {
        if crate::reader::recording() {
            let w = text_width(font, size, text);
            crate::reader::note(x, cy - size / 2.0, w, size, text);
        }
        self.run(font, size, x, cy, text, c);
    }

    fn run(&mut self, font: &FontVec, size: f32, x: f32, cy: f32, text: &str, c: Rgba) {
        let sf = font.as_scaled(PxScale::from(size));
        // Centre on the cap height so digits and capitals sit visually centred.
        let cap = sf.ascent() * 0.70;
        let baseline = (cy + cap / 2.0).round();
        let mut pen = x;
        let mut prev = None;
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            let glyph = id.with_scale_and_position(sf.scale(), ab_glyph::point(pen, baseline));
            pen += sf.h_advance(id);
            prev = Some(id);
            if let Some(outline) = font.outline_glyph(glyph) {
                let b = outline.px_bounds();
                outline.draw(|gx, gy, cov| {
                    let px = b.min.x as i32 + gx as i32;
                    let py = b.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 {
                        self.blend(px as usize, py as usize, c, cov);
                    }
                });
            }
        }
    }
}

/// The device pixels a run from `at`, `len` long, covers. Thin runs (hairlines,
/// ticks) keep one width wherever they sit, so at a scale such as 1.5 every 1.5 px
/// hairline is 2 px, never 1 here and 2 there; wider ones snap both edges so
/// neighbours still meet.
fn snap(at: f32, len: f32, max: usize) -> (usize, usize) {
    let a = at.round().max(0.0) as usize;
    let b = if len < 4.0 {
        a + (len.round() as usize).max((len > 0.0) as usize)
    } else {
        (at + len).round().max(0.0) as usize
    };
    (a, b.min(max))
}

/// Width of [`Canvas::caps`] text at `size`.
pub fn caps_width(font: &FontVec, size: f32, text: &str) -> f32 {
    let up = text.to_uppercase();
    let n = up.chars().count() as f32;
    text_width(font, size, &up) + size * crate::TRACK * (n - 1.0).max(0.0)
}

/// Width of `text` in pixels at `size`.
#[inline]
pub fn text_width(font: &FontVec, size: f32, text: &str) -> f32 {
    let sf = font.as_scaled(PxScale::from(size));
    let mut w = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = sf.glyph_id(ch);
        if let Some(p) = prev {
            w += sf.kern(p, id);
        }
        w += sf.h_advance(id);
        prev = Some(id);
    }
    w
}

#[inline]
fn premul(c: Rgba, cov: f32) -> [u8; 4] {
    let a = c.3 * cov;
    let q = |v: f32| (v * a * 255.0 + 0.5) as u8;
    [q(c.2), q(c.1), q(c.0), (a * 255.0 + 0.5) as u8]
}

#[inline]
fn sd_box(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32) -> f32 {
    let qx = (px - x - w / 2.0).abs() - w / 2.0;
    let qy = (py - y - h / 2.0).abs() - h / 2.0;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)
}

/// Segment a-b as a box `r` thick on each side, extended by `r` past each end.
#[inline]
fn sd_line(x: f32, y: f32, a: (f32, f32), b: (f32, f32), r: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy).max(1e-6);
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (x - (a.0 + b.0) / 2.0, y - (a.1 + b.1) / 2.0);
    let qx = (px * ux + py * uy).abs() - len / 2.0 - r;
    let qy = (py * ux - px * uy).abs() - r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)
}

/// A trace drawn by [`Canvas::live_trace`]: what it covers, and how to draw it again.
pub struct LiveTrace {
    /// The box it may touch, in buffer pixels: x, y, w, h.
    pub px: (usize, usize, usize, usize),
    under: Vec<[u8; 4]>,
    r: (f32, f32, f32, f32),
    kind: crate::Trace,
    phase: f32,
    th: f32,
    c: Rgba,
}

impl LiveTrace {
    /// Put back what was under it and draw it at `at` ([`crate::pulse`]), on the same
    /// canvas (or a copy of it). Damage [`LiveTrace::px`] after.
    pub fn step(&self, c: &mut Canvas, at: f32) {
        let (x, y, w, h) = self.px;
        if x + w > c.w || y + h > c.h {
            return;
        }
        let stride = c.w;
        let rows = c.buf.as_chunks_mut::<4>().0;
        for (k, src) in self.under.chunks_exact(w.max(1)).enumerate().take(h) {
            rows[(y + k) * stride + x..][..w].copy_from_slice(src);
        }
        c.trace(self.r, self.kind, self.phase + at, self.th, self.c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_stays_inside_the_canvas() {
        // A measuring pass (no pixels) and a rect starting on the right edge must not panic.
        Canvas {
            buf: &mut [],
            w: 0,
            h: 0,
        }
        .solid(10.0, 10.0, 0.4, 0.4, Rgba::hex(0xffffff, 1.0));
        let mut a = vec![0u8; 4 * 4 * 4];
        let mut c = Canvas {
            buf: &mut a,
            w: 4,
            h: 4,
        };
        c.solid(4.0, 4.0, 0.4, 0.4, Rgba::hex(0xffffff, 0.5));
        assert!(a.iter().all(|&b| b == 0));
    }

    #[test]
    fn live_trace_steps_in_place() {
        let (w, h) = (80, 30);
        let mut a = vec![0u8; w * h * 4];
        let mut c = Canvas { buf: &mut a, w, h };
        c.panel(0, 0, w, h, Rgba::hex(0x101020, 1.0));
        let l = c.live_trace(
            (10.0, 8.0, 60.0, 14.0),
            crate::Trace::Run,
            0.0,
            1.2,
            Rgba::hex(0x7d87f5, 1.0),
            0.25,
        );
        let first = a.clone();
        let mut c = Canvas { buf: &mut a, w, h };
        l.step(&mut c, 0.7);
        assert_ne!(a, first, "a new beat moves the trace");
        l.step(&mut Canvas { buf: &mut a, w, h }, 0.25);
        assert_eq!(a, first, "only the trace's own pixels change");
    }
}
