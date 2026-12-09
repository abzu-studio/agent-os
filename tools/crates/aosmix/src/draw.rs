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
    /// Overwrite every pixel with `c`.
    pub fn clear(&mut self, c: Rgba) {
        let px = premul(c, 1.0);
        self.buf.as_chunks_mut::<4>().0.fill(px);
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

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        self.shape(
            (cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0),
            c,
            |x, y| sd_circle(x, y, cx, cy, r),
        );
    }

    /// A line segment with round caps (thickness = 2 * r).
    pub fn capsule(&mut self, a: (f32, f32), b: (f32, f32), r: f32, c: Rgba) {
        let bb = (
            a.0.min(b.0) - r - 1.0,
            a.1.min(b.1) - r - 1.0,
            a.0.max(b.0) + r + 1.0,
            a.1.max(b.1) + r + 1.0,
        );
        self.shape(bb, c, |x, y| sd_capsule(x, y, a, b, r));
    }

    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        self.shape((x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0), c, |px, py| {
            sd_rrect(px, py, x, y, w, h, r)
        });
    }

    #[allow(clippy::too_many_arguments)]
    /// A rounded-rect outline `t` pixels thick, inside the rect.
    pub fn ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, c: Rgba) {
        self.shape((x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0), c, |px, py| {
            let d = sd_rrect(px, py, x, y, w, h, r);
            d.max(-d - t)
        });
    }

    #[allow(clippy::too_many_arguments)]
    /// Soft glow or shadow around a rounded rect, fading out over `blur` pixels.
    pub fn glow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, blur: f32, c: Rgba) {
        let bb = (x - blur, y - blur, x + w + blur, y + h + blur);
        self.shape(bb, c, |px, py| sd_rrect(px, py, x, y, w, h, r) / blur - 0.5);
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
fn premul(c: Rgba, cov: f32) -> [u8; 4] {
    let a = c.3 * cov;
    let q = |v: f32| (v * a * 255.0 + 0.5) as u8;
    [q(c.2), q(c.1), q(c.0), (a * 255.0 + 0.5) as u8]
}

#[inline]
fn sd_rrect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (px - x - w / 2.0).abs() - w / 2.0 + r;
    let qy = (py - y - h / 2.0).abs() - h / 2.0 + r;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn sd_circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r
}

#[inline]
fn sd_capsule(x: f32, y: f32, a: (f32, f32), b: (f32, f32), r: f32) -> f32 {
    let (pax, pay) = (x - a.0, y - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let len2 = bax * bax + bay * bay;
    let h = if len2 > 0.0 {
        ((pax * bax + pay * bay) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt() - r
}
