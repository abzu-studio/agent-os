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

    /// Blend `c` over whole pixels from (x0, y0) to (x1, y1).
    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba) {
        let px = |v: f32, m: usize| (v.round().max(0.0) as usize).min(m);
        for py in px(y0, self.h)..px(y1, self.h) {
            for qx in px(x0, self.w)..px(x1, self.w) {
                self.blend(qx, py, c, 1.0);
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

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.shape((x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0), c, |px, py| {
            sd_box(px, py, x, y, w, h)
        });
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

#[inline]
fn sd_box(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32) -> f32 {
    let qx = (px - x - w / 2.0).abs() - w / 2.0;
    let qy = (py - y - h / 2.0).abs() - h / 2.0;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)
}
