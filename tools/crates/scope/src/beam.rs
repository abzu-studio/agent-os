//! The beam: one line that draws everything voice shows. Every shape is a set of
//! polylines resampled to [`N`] points, so any shape morphs into any other point
//! by point (your voice into the agent's figure into the thing you asked about).
//!
//! It is drawn into a half-resolution layer the compositor scales up: a soft line,
//! and a body of grained glass inside every shape it closes, so a frame costs
//! about a millisecond for the box the beam covers and nothing elsewhere. Nothing
//! glows: the shapes read as matter, in voice's own opal colours.

use std::f32::consts::TAU;

/// Points per shape.
pub const N: usize = 720;

/// A point and the beam there: off (0, moved to), on (1, drawn from the point
/// before), or on along a shape that closes (2: the beam fills it).
pub type Pt = [f32; 3];
pub type Line = Vec<(f32, f32)>;

/// Polylines to `N` points spaced by length; the beam is off between polylines.
pub fn resample(lines: &[Line]) -> Vec<Pt> {
    let len = |l: &Line| l.windows(2).map(|p| dist(p[0], p[1])).sum::<f32>();
    let lens: Vec<f32> = lines.iter().map(len).collect();
    let tot = lens.iter().sum::<f32>().max(1e-3);
    let mut out: Vec<Pt> = Vec::with_capacity(N);
    for (li, l) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        let left = N - out.len();
        let n = if li == lines.len() - 1 {
            left
        } else {
            ((N as f32 * lens[li] / tot).round() as usize).clamp(2, left)
        };
        let shut = l.len() > 3 && dist(l[0], l[l.len() - 1]) < 0.5;
        let (mut j, mut at) = (0, 0.0);
        for i in 0..n {
            let d = if n > 1 {
                lens[li] * i as f32 / (n - 1) as f32
            } else {
                0.0
            };
            while j + 2 < l.len() && at + dist(l[j], l[j + 1]) < d {
                at += dist(l[j], l[j + 1]);
                j += 1;
            }
            let (a, b) = (l[j], l[(j + 1).min(l.len() - 1)]);
            let f = ((d - at) / dist(a, b).max(1e-6)).clamp(0.0, 1.0);
            let on = if i == 0 && !out.is_empty() {
                0.0
            } else if shut {
                2.0
            } else {
                1.0
            };
            out.push([a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f, on]);
        }
    }
    while out.len() < N {
        let p = out.last().copied().unwrap_or([0.0, 0.0, 0.0]);
        out.push(p);
    }
    out.truncate(N);
    out
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

pub fn ease(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// `a` turning into `b` (0..1): a wave runs along the line, so it is rewritten
/// from one end to the other rather than tangling all at once.
pub fn mix(a: &[Pt], b: &[Pt], k: f32) -> Vec<Pt> {
    let n = a.len().max(1) as f32;
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(i, (p, q))| {
            let k = k * 1.6 - i as f32 / n * 0.6;
            let e = ease(k);
            [
                p[0] + (q[0] - p[0]) * e,
                p[1] + (q[1] - p[1]) * e,
                if k < 0.5 { p[2] } else { q[2] },
            ]
        })
        .collect()
}

pub fn hash(n: f32) -> f32 {
    let s = (n * 127.1).sin() * 43758.547;
    s - s.floor()
}

pub fn noise(v: f32) -> f32 {
    let (i, f) = (v.floor(), v - v.floor());
    let g = f * f * (3.0 - 2.0 * f);
    hash(i) + (hash(i + 1.0) - hash(i)) * g
}

/// A voice trace across `x0..x1` at `y0`: `env(age)` is the loudness `age` seconds
/// ago; the newest sound is at the centre and spreads outwards, like ripples.
pub fn wave(t: f32, env: impl Fn(f32) -> f32, y0: f32, amp: f32, x0: f32, x1: f32) -> Line {
    (0..=240)
        .map(|i| {
            let f = i as f32 / 240.0;
            let e = env((f - 0.5).abs() * 2.2);
            let w = (std::f32::consts::PI * f).sin().powi(2);
            let s = (f * 46.0 + t * 11.0).sin() * 0.55
                + (noise(f * 80.0 + t * 24.0) - 0.5) * 0.9
                + (f * 17.0 - t * 5.0).sin() * 0.25;
            (x0 + (x1 - x0) * f, y0 + amp * e * w * s)
        })
        .collect()
}

/// The agent thinking: a Lissajous knot turning in space, in perspective. Each
/// request gets its own knot (`seed` picks the ratios), and it ripples and
/// turns faster with `energy` (0..1): the agent's output as it arrives.
pub fn liss(t: f32, (cx, cy): (f32, f32), s: f32, seed: f32, energy: f32) -> Line {
    const KNOTS: [[f32; 3]; 6] = [
        [3.0, 4.0, 5.0],
        [2.0, 3.0, 5.0],
        [3.0, 5.0, 4.0],
        [4.0, 3.0, 5.0],
        [2.0, 5.0, 3.0],
        [5.0, 4.0, 3.0],
    ];
    let [kx, ky, kz] = KNOTS[seed as usize % KNOTS.len()];
    let (sa, ca) = (t * 0.5 + seed).sin_cos();
    let (sb, cb) = (0.38 + (t * 0.23).sin() * 0.2).sin_cos();
    (0..=480)
        .map(|i| {
            let th = i as f32 / 480.0 * TAU;
            let r = 1.0 + energy * 0.16 * (th * 9.0 - t * 14.0).sin();
            let (x, y, z) = (
                (kx * th + t * 0.3).sin() * r,
                (ky * th).sin() * r,
                (kz * th + t * 0.2).sin() * r,
            );
            let (x, z) = (x * ca + z * sa, z * ca - x * sa);
            let (y, z) = (y * cb - z * sb, y * sb + z * cb);
            let f = 1.0 / (1.0 + z * 0.28);
            (cx + x * s * 1.2 * f, cy + y * s * f)
        })
        .collect()
}

/// A circle of radius `r`.
pub fn ring(cx: f32, cy: f32, r: f32) -> Line {
    (0..=96)
        .map(|i| {
            let a = i as f32 / 96.0 * TAU;
            (cx + a.cos() * r, cy + a.sin() * r)
        })
        .collect()
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Line {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]
}

/// A logic-analyser lane: low, then high for `on` of the width, then low.
pub fn pulse(x: f32, y: f32, w: f32, h: f32, on: (f32, f32)) -> Line {
    let (a, b) = (x + w * on.0, x + w * on.1);
    vec![(x, y), (a, y), (a, y - h), (b, y - h), (b, y), (x + w, y)]
}

/// The beam's planes (its line, and the glass inside what it closes) and where
/// it drew last.
pub struct Plane {
    pub w: usize,
    pub h: usize,
    core: Vec<u8>,
    body: Vec<u8>,
    grain: Vec<i8>,
    /// What this frame drew, its trail included: x0, y0, x1, y1 in plane pixels
    /// (empty when x0 >= x1).
    pub dirty: Bx,
    /// The boxes of the last [`TRAIL`] frames, the newest at `at`.
    ring: [Bx; TRAIL],
    at: usize,
}

pub type Bx = (usize, usize, usize, usize);
const EMPTY: Bx = (usize::MAX, usize::MAX, 0, 0);

/// The beam fades where it has left (110/256 a frame, gone in 7), so a move
/// leaves a soft trail and not copies of the line.
const TRAIL: usize = 7;
const FADE: u16 = 110;

fn union(a: Bx, b: Bx) -> Bx {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

/// The grain's tile (a power of two) and how far it moves the glass (0..1).
const GRAIN: usize = 64;
const ROUGH: f32 = 0.16;
/// Steps of colour across the opal, and how many times it runs there and back
/// across the screen's width.
pub const HUES: usize = 32;
const RUNS: usize = 2;

impl Plane {
    pub fn new(w: usize, h: usize) -> Plane {
        Plane {
            w,
            h,
            core: vec![0; w * h],
            body: vec![0; w * h],
            grain: (0..GRAIN * GRAIN)
                .map(|i| ((hash(i as f32 * 0.731) - 0.5) * 254.0) as i8)
                .collect(),
            dirty: (0, 0, 0, 0),
            ring: [EMPTY; TRAIL],
            at: 0,
        }
    }

    /// Start a frame: the last ones fade (`trail` false: they are gone at once).
    pub fn clear(&mut self, trail: bool) {
        let (x0, y0, x1, y1) = self.dirty;
        for y in y0..y1 {
            let r = y * self.w + x0..y * self.w + x1;
            for row in [&mut self.core[r.clone()], &mut self.body[r]] {
                if trail {
                    row.iter_mut()
                        .for_each(|v| *v = ((*v as u16 * FADE) >> 8) as u8);
                } else {
                    row.fill(0);
                }
            }
        }
        if !trail {
            self.ring = [EMPTY; TRAIL];
        }
        self.at = (self.at + 1) % TRAIL;
        self.ring[self.at] = EMPTY;
        let d = self.ring.iter().fold(EMPTY, |a, b| union(a, *b));
        self.dirty = if d.0 >= d.2 {
            (self.w, self.h, 0, 0)
        } else {
            d
        };
    }

    /// The box around `x0..x1`, `y0..y1` and `pad` more, inside the plane; it is
    /// drawn in from now on.
    fn grow(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, pad: f32) -> Bx {
        let c = |v: f32, m: usize| (v.max(0.0) as usize).min(m);
        let b = (
            c(x0.floor() - pad, self.w),
            c(y0.floor() - pad, self.h),
            c(x1.ceil() + pad, self.w),
            c(y1.ceil() + pad, self.h),
        );
        self.dirty = union(self.dirty, b);
        self.ring[self.at] = union(self.ring[self.at], b);
        b
    }

    /// Draw a shape (in screen units; `k` turns them into plane pixels) at
    /// brightness `a` (0..1): an anti-aliased core about two plane pixels wide.
    pub fn stroke(&mut self, pts: &[Pt], k: f32, a: f32, wide: f32) {
        // A beam that moves fast is dim: a stretch much longer than the usual step
        // (two shapes far apart, halfway through a morph) fades instead of spiking.
        let on = || pts.windows(2).filter(|s| s[1][2] > 0.0);
        let len = |s: &[Pt]| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]);
        let (sum, n) = on()
            .map(len)
            .filter(|l| *l > 0.05)
            .fold((0.0, 0.0), |(s, n), l| (s + l, n + 1.0));
        let step = sum / f32::max(n, 1.0) * 2.5;
        for s in on() {
            let a = a * (step / len(s).max(1e-3)).powi(2).min(1.0);
            let (p, q) = ((s[0][0] * k, s[0][1] * k), (s[1][0] * k, s[1][1] * k));
            let (x0, y0, x1, y1) = self.grow(
                p.0.min(q.0),
                p.1.min(q.1),
                p.0.max(q.0),
                p.1.max(q.1),
                wide + 1.0,
            );
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                let row = &mut self.core[y * self.w..][..self.w];
                for (x, v) in row.iter_mut().enumerate().take(x1).skip(x0) {
                    let px = x as f32 + 0.5;
                    let h = (((px - p.0) * dx + (py - p.1) * dy) / l2).clamp(0.0, 1.0);
                    let d = (px - p.0 - dx * h).hypot(py - p.1 - dy * h);
                    if d < 0.6 + wide {
                        let i = (0.6 + wide - d).min(1.0) * a * 255.0;
                        *v = (*v).max(i as u8);
                    }
                }
            }
        }
    }

    /// Glass inside every shape the beam closes, lighter at its top. A shape
    /// halfway to another counts by most of its points, so it stays filled as it turns.
    pub fn fill(&mut self, pts: &[Pt], k: f32) {
        let mut xs: Vec<f32> = Vec::new();
        let mut at = 0;
        while at < pts.len() {
            let n = 1 + pts[at + 1..].iter().take_while(|p| p[2] > 0.0).count();
            let run = &pts[at..at + n];
            at += n;
            if n < 12 || run.iter().filter(|p| p[2] > 1.5).count() * 2 < n {
                continue;
            }
            let (y0, y1) = run.iter().fold((f32::MAX, f32::MIN), |m, p| {
                (m.0.min(p[1] * k), m.1.max(p[1] * k))
            });
            let (x0, x1) = run.iter().fold((f32::MAX, f32::MIN), |m, p| {
                (m.0.min(p[0] * k), m.1.max(p[0] * k))
            });
            let area = (x1 - x0) * (y1 - y0);
            if area < 64.0 || area > (self.w * self.h) as f32 * 0.7 {
                continue;
            }
            for y in (y0.max(0.0) as usize)..(y1.ceil() as usize).min(self.h) {
                let sy = y as f32 + 0.5;
                xs.clear();
                for i in 0..n {
                    let (p, q) = (run[i], run[(i + 1) % n]);
                    let (py, qy) = (p[1] * k, q[1] * k);
                    if (py <= sy) != (qy <= sy) {
                        xs.push((p[0] + (sy - py) / (qy - py) * (q[0] - p[0])) * k);
                    }
                }
                xs.sort_by(f32::total_cmp);
                let v = (62.0 - 38.0 * (sy - y0) / (y1 - y0)) as u8;
                let c = |x: f32| (x.max(0.0) as usize).min(self.w);
                for s in xs.as_chunks::<2>().0 {
                    self.body[y * self.w + c(s[0])..y * self.w + c(s[1])]
                        .iter_mut()
                        .for_each(|b| *b = (*b).max(v));
                }
            }
        }
    }

    /// Write the box `(x0, y0, x1, y1)` of `buf` (BGRA premultiplied, `w` wide):
    /// the line over the glass of `skin`, transparent where the beam isn't.
    /// `flow` slides the colours along; `tick` moves the grain (a frame count;
    /// hold both for a still picture).
    pub fn composite(&self, buf: &mut [u8], b: Bx, skin: &Skin, flow: usize, tick: usize) {
        let px = buf.as_chunks_mut::<4>().0;
        // Fixed point: the colour step at a pixel is (x * kx + y * ky) >> 12, there and back.
        let kx = ((HUES * 2 * RUNS) << 12) / self.w;
        let (ky, m) = (kx * 2 / 3, GRAIN - 1);
        let (nx, ny) = (tick * 23, tick * 41);
        for y in b.1..b.3 {
            let core = &self.core[y * self.w..][..self.w];
            let body = &self.body[y * self.w..][..self.w];
            let out = &mut px[y * self.w..][..self.w];
            let grain = &self.grain[((y + ny) & m) * GRAIN..][..GRAIN];
            let hy = y * ky + (flow << 12);
            for x in b.0..b.2 {
                if core[x] | body[x] == 0 {
                    out[x] = [0; 4];
                    continue;
                }
                let line = core[x] as f32 * skin.line;
                let soft = body[x] as f32
                    * skin.glass
                    * (1.0 + grain[(x + nx) & m] as f32 * (ROUGH / 127.0))
                    * (1.0 - line);
                let v = ((x * kx + hy) >> 12) % (HUES * 2);
                let (ink, tint) = skin.hues[v.min(HUES * 2 - 1 - v)];
                let ch = |i: usize| ((ink[i] * line + tint[i] * soft) * 255.0) as u8;
                out[x] = [ch(2), ch(1), ch(0), ((line + soft) * 255.0) as u8];
            }
        }
    }
}

/// How the beam is laid down: at each step of colour, the line's own and the
/// tint of its glass; how wide the line is (plane pixels), and how much of each
/// shows per unit of its plane.
pub struct Skin {
    pub wide: f32,
    hues: [([f32; 3], [f32; 3]); HUES],
    line: f32,
    glass: f32,
}

/// Voice's own colours, 0..1, an opal: sky, lavender, rose, peach.
fn opal(v: f32) -> [f32; 3] {
    const STOPS: [[f32; 3]; 4] = [
        [0.70, 0.86, 1.0],
        [0.82, 0.78, 1.0],
        [1.0, 0.80, 0.88],
        [1.0, 0.88, 0.76],
    ];
    let v = v.clamp(0.0, 1.0) * 3.0;
    let (i, f) = ((v as usize).min(2), v - (v as usize).min(2) as f32);
    std::array::from_fn(|c| STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * f)
}

/// The stretch of the opal a moment is lit in: you in the cool end, the agent
/// warmer as it goes from thinking to acting to speaking.
pub const COOL: (f32, f32) = (0.0, 0.42);
pub const THINK: (f32, f32) = (0.22, 0.64);
pub const ACT: (f32, f32) = (0.4, 0.84);
pub const WARM: (f32, f32) = (0.56, 1.0);

/// The colour at `f` (0..1) of the stretch `span`, `err` (0..1) of the way to red.
pub fn tint(span: (f32, f32), f: f32, err: f32) -> [f32; 3] {
    let c = opal(span.0 + (span.1 - span.0) * f);
    let red = [1.0, 0.27 + 0.2 * f, 0.3];
    std::array::from_fn(|i| c[i] + (red[i] - c[i]) * err)
}

/// The beam's skin for the stretch `span` of the colours: a soft line, nearly
/// white, that rims a satin body.
pub fn skin(span: (f32, f32), err: f32) -> Skin {
    Skin {
        wide: 1.3,
        hues: std::array::from_fn(|h| {
            let c = tint(span, h as f32 / (HUES - 1) as f32, err);
            (c.map(|x| x + (1.0 - x) * 0.85 * (1.0 - err)), c)
        }),
        line: 0.5 / 255.0,
        glass: 0.72 / 62.0,
    }
}
