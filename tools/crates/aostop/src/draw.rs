//! Tiny software renderer: anti-aliased shapes from signed distance
//! functions, plus glyphs from ab_glyph. Draws straight into the wl_shm
//! buffer (ARGB8888, premultiplied, little endian = B G R A in memory).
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
    /// Square glass over the compositor's blur, filling the canvas: a see-through
    /// `tint` that thickens downwards and a sheen that rises within `band` px of
    /// the edges, no border line. Rows are uniform away from the edges, so each
    /// row is computed once and copied: a full-screen tile costs about a memset.
    /// Writes the pixels (no blend): draw it first.
    pub fn glass(&mut self, tint: Rgba, band: f32) {
        let (w, h) = (self.w, self.h);
        let px = |a: f32, lit: f32| {
            let ta = a * (1.0 - lit);
            let ch = |c: f32| ((c * ta + lit) * 255.0 + 0.5) as u8;
            [
                ch(tint.2),
                ch(tint.1),
                ch(tint.0),
                ((lit + ta) * 255.0 + 0.5) as u8,
            ]
        };
        let sheen = |d: usize| 0.10 * (1.0 - d as f32 / band).max(0.0).powi(2);
        let edge = (band.ceil() as usize).min(w / 2);
        for (y, row) in self
            .buf
            .as_chunks_mut::<4>()
            .0
            .chunks_exact_mut(w)
            .take(h)
            .enumerate()
        {
            let a = tint.3 + 0.12 * (y as f32 / h as f32 - 0.5);
            let dy = y.min(h - 1 - y);
            row.fill(px(a, sheen(dy)));
            for i in 0..edge {
                let p = px(a, sheen(i.min(dy)));
                (row[i], row[w - 1 - i]) = (p, p);
            }
        }
    }

    /// An area graph of `vals` (0..1, oldest first) over `(x, y, w, h)`: the accent
    /// gradient rising from `ab.0` at the floor to `ab.1` at the top, under a
    /// brighter line along its top edge.
    pub fn area(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        vals: &[f32],
        ab: (Rgba, Rgba),
        line: Rgba,
    ) {
        if vals.len() < 2 {
            return;
        }
        let n = (vals.len() - 1) as f32;
        let x0 = x.max(0.0) as usize;
        let x1 = ((x + w) as usize).min(self.w);
        let lw = (h / 40.0).max(1.0);
        let top = |px: f32| {
            let f = ((px - x) / w * n).clamp(0.0, n);
            let i = (f as usize).min(vals.len() - 2);
            let v = vals[i] + (vals[i + 1] - vals[i]) * (f - i as f32);
            y + h * (1.0 - v.clamp(0.0, 1.0))
        };
        for px in x0..x1 {
            let (t, tn) = (top(px as f32 + 0.5), top(px as f32 + 1.5));
            // The line spans from this column's top to the next one's, so steep
            // edges stay unbroken.
            let (lo, hi) = (t.min(tn), t.max(tn));
            let y0 = (lo - lw - 1.0).floor().max(0.0) as usize;
            for py in y0..((y + h) as usize).min(self.h) {
                let cy = py as f32 + 0.5;
                let k = ((y + h - cy) / h).clamp(0.0, 1.0);
                let m = |p: f32, q: f32| p + (q - p) * k;
                let (a, b) = ab;
                let fill = (cy - t + 0.5).clamp(0.0, 1.0);
                self.blend(
                    px,
                    py,
                    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3)),
                    fill,
                );
                let d = (lo - cy).max(cy - hi).max(0.0);
                self.blend(px, py, line, (lw / 2.0 + 0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    /// Bars, one per value, from the floor of `(x, y, w, h)` with `gap`-px gaps,
    /// each the accent gradient by height (deep at the floor, `ab.1` on top).
    pub fn bars(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        vals: &[f32],
        gap: f32,
        ab: (Rgba, Rgba),
    ) {
        let n = vals.len().max(1) as f32;
        let bw = (w + gap) / n - gap;
        for (i, &v) in vals.iter().enumerate() {
            let bx = x + i as f32 * (bw + gap);
            let top = (y + h * (1.0 - v.clamp(0.0, 1.0))).round();
            // One fill per pixel row: the colour follows the height.
            for py in top as usize..(y + h).round() as usize {
                let k = ((y + h - py as f32) / h).clamp(0.0, 1.0);
                let m = |p: f32, q: f32| p + (q - p) * k;
                let (a, b) = ab;
                let c = Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3));
                self.fill(bx, py as f32, bx + bw, py as f32 + 1.0, c);
            }
        }
    }

    /// A retro LED meter over `(x, y, w, h)`: one column per value (0..1), each
    /// a stack of `cell`-px cells with `gap`-px gaps, lit from the floor up in
    /// the accent gradient (`ab`: floor, top) and dark cells left as `off`.
    /// Cells are whole pixels and filled straight, no anti-aliasing to pay for.
    #[allow(clippy::too_many_arguments)]
    pub fn cells(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        vals: &[f32],
        cell: f32,
        gap: f32,
        ab: (Rgba, Rgba),
        off: Rgba,
    ) {
        let cols = vals.len().max(1) as f32;
        let rows = ((h + gap) / (cell + gap)).floor().max(1.0);
        let cw = (w + gap) / cols - gap;
        let floor = y + h;
        for (i, &v) in vals.iter().enumerate() {
            let cx = x + i as f32 * (cw + gap);
            // Anything above nothing lights a cell, so a quiet meter still reads.
            let lit = if v > 0.005 {
                (v.min(1.0) * rows).ceil()
            } else {
                0.0
            };
            for r in 0..rows as usize {
                let top = floor - (r as f32 + 1.0) * (cell + gap) + gap;
                let k = r as f32 / (rows - 1.0).max(1.0);
                let m = |p: f32, q: f32| p + (q - p) * k;
                let (a, b) = ab;
                let c = if (r as f32) < lit {
                    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3))
                } else {
                    off
                };
                self.fill(cx, top, cx + cw, top + cell, c);
            }
        }
    }

    /// Blend `c` over whole pixels from (x0, y0) to (x1, y1), in integer math:
    /// the card panes cover much of the window.
    pub fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba) {
        let px = |v: f32, m: usize| (v.round().max(0.0) as usize).min(m);
        let (x0, x1) = (px(x0, self.w), px(x1, self.w));
        let a = (c.3 * 255.0 + 0.5) as u16;
        let src = [c.2, c.1, c.0, 1.0].map(|v| (v * c.3 * 255.0 + 0.5) as u16);
        for py in px(y0, self.h)..px(y1, self.h) {
            let row = &mut self.buf[(py * self.w + x0) * 4..(py * self.w + x1) * 4];
            for d in row.as_chunks_mut::<4>().0 {
                for k in 0..4 {
                    d[k] = (src[k] + (d[k] as u16 * (255 - a) + 127) / 255).min(255) as u8;
                }
            }
        }
    }

    /// Source-over blend of `c` at coverage `cov` (0..1).
    #[inline]
    fn blend(&mut self, x: usize, y: usize, c: Rgba, cov: f32) {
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

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.fill(x, y, x + w, y + h, c);
    }

    /// Draw `text` with its left edge at `x` and vertically centred on `cy`.
    pub fn text(&mut self, font: &FontVec, size: f32, x: f32, cy: f32, text: &str, c: Rgba) {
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
