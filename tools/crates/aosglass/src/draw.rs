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
    /// Square glass over the compositor's blur: a see-through `tint` that
    /// thickens downwards, a sheen that rises within `band` px of the edges
    /// (glass looks thicker at a grazing angle), and no border line. One pass, written once per
    /// redraw: no per-frame cost and nothing read from behind the surface.
    /// Away from the edges a row is one colour, so it is filled at once: a
    /// full-window pane costs about a memset.
    /// Writes the pixels (no blend): draw it first.
    pub fn glass(&mut self, x: usize, y: usize, w: usize, h: usize, tint: Rgba, band: f32) {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x >= x1 {
            return;
        }
        // `d`: distance to the nearest edge. No rim line: a soft sheen along the edges.
        let px = |a: f32, d: usize| {
            let s = (1.0 - d as f32 / band).max(0.0);
            let lit = 0.10 * s * s;
            // Tint, then white `lit` over it.
            let ch = |c: f32| ((c * a * (1.0 - lit) + lit) * 255.0 + 0.5) as u8;
            let al = lit + a * (1.0 - lit);
            [ch(tint.2), ch(tint.1), ch(tint.0), (al * 255.0 + 0.5) as u8]
        };
        let edge = (band.ceil().max(0.0) as usize).min(w);
        let stride = self.w;
        let rows = self.buf.as_chunks_mut::<4>().0;
        for py in y..y1 {
            let j = py - y;
            let a = tint.3 + 0.12 * (j as f32 / h as f32 - 0.5);
            let dy = j.min(h - 1 - j);
            let row = &mut rows[py * stride + x..py * stride + x1];
            row.fill(px(a, dy));
            for i in 0..edge {
                for c in [i, w - 1 - i] {
                    if c < row.len() {
                        row[c] = px(a, c.min(w - 1 - c).min(dy));
                    }
                }
            }
        }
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
