//! Software drawing into the wl_shm buffer (ARGB8888 premultiplied, little
//! endian = B G R A in memory): square fills, gradients, soft shadows and
//! glyph coverage from cosmic-text, all clipped to `clip`.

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
    /// Drawing stays inside this box (x0, y0, x1, y1), in pixels.
    pub clip: (i32, i32, i32, i32),
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u8], w: usize, h: usize) -> Self {
        Canvas {
            buf,
            w,
            h,
            clip: (0, 0, w as i32, h as i32),
        }
    }

    pub fn full(&mut self) {
        self.clip = (0, 0, self.w as i32, self.h as i32);
    }

    /// Clip to `(x, y, w, h)` within the whole buffer.
    pub fn clip_to(&mut self, (x, y, w, h): (f32, f32, f32, f32)) {
        let (cw, ch) = (self.w as i32, self.h as i32);
        self.clip = (
            (x.floor() as i32).clamp(0, cw),
            (y.floor() as i32).clamp(0, ch),
            ((x + w).ceil() as i32).clamp(0, cw),
            ((y + h).ceil() as i32).clamp(0, ch),
        );
    }

    /// The window's glass: `tint` over the compositor's blur, a little denser
    /// towards the bottom. Writes (no blend): draw it first.
    pub fn glass(&mut self, tint: u32, a: f32) {
        let c = Rgba::hex(tint, 1.0);
        let h = self.h.max(1) as f32;
        for (y, row) in self.buf.chunks_exact_mut(self.w * 4).enumerate() {
            let al = (a + 0.05 * (y as f32 / h - 0.5)).clamp(0.0, 1.0);
            let px = premul(c, al);
            row.as_chunks_mut::<4>().0.fill(px);
        }
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Rgba, cov: f32) {
        let a = c.3 * cov;
        let (x0, y0, x1, y1) = self.clip;
        if a <= 0.0 || x < x0 || y < y0 || x >= x1 || y >= y1 {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        let d = &mut self.buf[i..i + 4];
        let inv = 1.0 - a;
        let src = [c.2 * a, c.1 * a, c.0 * a, a];
        for k in 0..4 {
            d[k] = (src[k] * 255.0 + d[k] as f32 * inv + 0.5).min(255.0) as u8;
        }
    }

    /// A square fill with anti-aliased fractional edges.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.span(x, y, w, h, |_, _| c);
    }

    /// A rect whose colour runs from `ab.0` to `ab.1`, left to right, or top
    /// to bottom when `down`.
    pub fn grad(&mut self, x: f32, y: f32, w: f32, h: f32, ab: (Rgba, Rgba), down: bool) {
        let (a, b) = ab;
        self.span(x, y, w, h, |px, py| {
            let k = if down { (py - y) / h } else { (px - x) / w }.clamp(0.0, 1.0);
            let m = |p: f32, q: f32| p + (q - p) * k;
            Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3))
        });
    }

    fn span(&mut self, x: f32, y: f32, w: f32, h: f32, col: impl Fn(f32, f32) -> Rgba) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (x.floor() as i32).max(cx0);
        let y0 = (y.floor() as i32).max(cy0);
        let x1 = ((x + w).ceil() as i32).min(cx1);
        let y1 = ((y + h).ceil() as i32).min(cy1);
        for py in y0..y1 {
            let fy = py as f32;
            let cy = (fy + 1.0).min(y + h) - fy.max(y);
            for px in x0..x1 {
                let fx = px as f32;
                let cx = (fx + 1.0).min(x + w) - fx.max(x);
                self.blend(px, py, col(fx + 0.5, fy + 0.5), (cx * cy).clamp(0.0, 1.0));
            }
        }
    }

    /// Soft shadow around a rect, fading out over `blur` pixels.
    pub fn glow(&mut self, x: f32, y: f32, w: f32, h: f32, blur: f32, c: Rgba) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ((x - blur).floor() as i32).max(cx0);
        let y0 = ((y - blur).floor() as i32).max(cy0);
        let x1 = ((x + w + blur).ceil() as i32).min(cx1);
        let y1 = ((y + h + blur).ceil() as i32).min(cy1);
        for py in y0..y1 {
            for px in x0..x1 {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let dx = (x - fx).max(fx - x - w).max(0.0);
                let dy = (y - fy).max(fy - y - h).max(0.0);
                let d = dx.hypot(dy);
                if d > 0.0 {
                    let k = 1.0 - d / blur;
                    self.blend(px, py, c, (k * k).max(0.0));
                }
            }
        }
    }
}

#[inline]
fn premul(c: Rgba, a: f32) -> [u8; 4] {
    let q = |v: f32| (v * a * 255.0 + 0.5) as u8;
    [q(c.2), q(c.1), q(c.0), (a * 255.0 + 0.5) as u8]
}

/// Encode a premultiplied BGRA buffer as a PPM over a dark backdrop (previews).
pub fn ppm(buf: &[u8], w: usize, h: usize, bg: u32) -> Vec<u8> {
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    let b = [bg & 255, bg >> 8 & 255, bg >> 16 & 255];
    for px in buf.as_chunks::<4>().0 {
        for k in [2, 1, 0] {
            out.push((px[k] as u32 + b[k] * (255 - px[3] as u32) / 255).min(255) as u8);
        }
    }
    out
}
