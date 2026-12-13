//! The task manager's own drawing on top of the shared renderer
//! (`ink::draw`): area graphs, bars, LED meters and integer fills.

use ink::draw::{Canvas, Rgba};

pub trait Plot {
    /// An area graph of `vals` (0..1, oldest first) over `(x, y, w, h)`: the accent
    /// gradient rising from `ab.0` at the floor to `ab.1` at the top, under a
    /// brighter line along its top edge.
    fn area(&mut self, r: (f32, f32, f32, f32), vals: &[f32], ab: (Rgba, Rgba), line: Rgba);

    /// Bars, one per value, from the floor of `(x, y, w, h)` with `gap`-px gaps,
    /// each the accent gradient by height (deep at the floor, `ab.1` on top).
    fn bars(&mut self, r: (f32, f32, f32, f32), vals: &[f32], gap: f32, ab: (Rgba, Rgba));

    /// A retro LED meter over `(x, y, w, h)`: one column per value (0..1), each
    /// a stack of `cell`-px cells with `gap`-px gaps, lit from the floor up in
    /// the accent gradient (`ab`: floor, top) and dark cells left as `off`.
    /// Cells are whole pixels and filled straight, no anti-aliasing to pay for.
    #[allow(clippy::too_many_arguments)]
    fn cells(
        &mut self,
        r: (f32, f32, f32, f32),
        vals: &[f32],
        cell: f32,
        gap: f32,
        ab: (Rgba, Rgba),
        off: Rgba,
    );

    /// Blend `c` over whole pixels from (x0, y0) to (x1, y1), in integer math:
    /// the card panes cover much of the window.
    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba);
}

impl Plot for Canvas<'_> {
    fn area(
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

    fn bars(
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

    #[allow(clippy::too_many_arguments)]
    fn cells(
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

    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba) {
        if c.3 <= 0.0 {
            return; // nothing to blend: unlit cells over another meter
        }
        let px = |v: f32, m: usize| (v.round().max(0.0) as usize).min(m);
        let (x0, x1) = (px(x0, self.w), px(x1, self.w));
        // A cell narrower than a pixel (many threads, a narrow tile) can round to
        // an empty or backwards span.
        if x1 <= x0 {
            return;
        }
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
}
