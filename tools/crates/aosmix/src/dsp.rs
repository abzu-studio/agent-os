//! The engine: every strip and bus, the bus matrix and the meters, in one
//! pass per 32-sample chunk. Dynamics and gains are computed once per chunk
//! and ramped across it, so nothing clicks and the per-sample work is a few
//! multiply-adds. No allocation, locking or syscalls: safe for the RT thread.

use crate::mix::*;

pub const C: usize = 32;
pub type Block = [[f32; C]; N];
/// Keeps filter state out of the denormal range during silence (-360 dB).
const DN: f32 = 1e-18;

#[derive(Clone, Copy, Default)]
struct Bq {
    b: [f32; 5],
    z: [[f32; 2]; 2],
}

impl Bq {
    /// RBJ cookbook shelf (k = -1 low, 1 high) or peak (k = 0), `g` dB.
    fn new(k: i8, f: f32, g: f32, sr: f32) -> Self {
        let a = 10f32.powf(g / 40.0);
        let w = std::f32::consts::TAU * f / sr;
        let (s, c) = w.sin_cos();
        let (b, d) = if k == 0 {
            let al = s / 1.4; // Q 0.7
            (
                [1.0 + al * a, -2.0 * c, 1.0 - al * a],
                [1.0 + al / a, -2.0 * c, 1.0 - al / a],
            )
        } else {
            let (k, q) = (k as f32, 2.0 * a.sqrt() * s / std::f32::consts::SQRT_2);
            let (p, m) = (a + 1.0, a - 1.0);
            (
                [
                    a * (p + k * m * c + q),
                    -2.0 * k * a * (m + k * p * c),
                    a * (p + k * m * c - q),
                ],
                [
                    p - k * m * c + q,
                    2.0 * k * (m - k * p * c),
                    p - k * m * c - q,
                ],
            )
        };
        Bq {
            b: [
                b[0] / d[0],
                b[1] / d[0],
                b[2] / d[0],
                d[1] / d[0],
                d[2] / d[0],
            ],
            z: [[0.0; 2]; 2],
        }
    }
    #[inline]
    fn run(&mut self, x: &mut [f32; C], ch: usize) {
        let ([b0, b1, b2, a1, a2], z) = (self.b, &mut self.z[ch]);
        for v in x {
            let y = b0 * (*v + DN) + z[0];
            z[0] = b1 * *v - a1 * y + z[1];
            z[1] = b2 * *v - a2 * y;
            *v = y;
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Ch {
    eq: [Bq; 3],
    eq_on: [bool; 3],
    eq_key: [f32; 3],
    gate: f32,
    env: f32,
    gain: [f32; 2],
    send: [f32; BUS],
}

pub struct Engine {
    sr: f32,
    ch: [Ch; N],
}

#[inline]
fn ramp(x: &mut [f32; C], from: f32, to: f32) {
    let d = (to - from) / C as f32;
    for (i, v) in x.iter_mut().enumerate() {
        *v *= from + d * (i + 1) as f32;
    }
}

fn peak(x: &[f32; C]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Engine {
            sr,
            ch: [Ch::default(); N],
        }
    }

    /// One chunk: `inp` holds the 12 input channels (mic denoised, mic raw,
    /// In 2 L/R, In 3 L/R, Game, Chat, Music), `out` gets the 6 buses L/R.
    pub fn run(&mut self, s: &Shared, inp: &Block, out: &mut Block) {
        let solo = (0..IN).any(|c| s.flags(c) & SOLO != 0);
        for o in out.iter_mut() {
            o.fill(0.0);
        }
        for c in 0..N {
            let f = s.flags(c);
            let mut x = match c {
                0 => [inp[(f & DENOISE == 0) as usize]; 2],
                1..IN => [inp[2 * c], inp[2 * c + 1]],
                _ => [out[2 * (c - IN)], out[2 * (c - IN) + 1]],
            };
            let silent = f & MUTE != 0 || (c < IN && solo && f & SOLO == 0);
            self.process(c, s, f, silent, &mut x);
            let k = &mut self.ch[c];
            for (i, v) in x.iter().enumerate() {
                s.peak(c, i, peak(v));
            }
            if c < IN {
                for b in 0..BUS {
                    let to = if f & route(b) != 0 { 1.0 } else { 0.0 };
                    let from = std::mem::replace(&mut k.send[b], to);
                    if from + to > 0.0 {
                        for i in 0..2 {
                            let mut y = x[i];
                            ramp(&mut y, from, to);
                            for (o, v) in out[2 * b + i].iter_mut().zip(y) {
                                *o += v;
                            }
                        }
                    }
                }
            } else {
                let b = c - IN;
                [out[2 * b], out[2 * b + 1]] = x;
            }
        }
    }

    fn process(&mut self, c: usize, s: &Shared, f: u32, silent: bool, x: &mut [[f32; C]; 2]) {
        let (sr, k) = (self.sr, &mut self.ch[c]);
        // EQ: redesign a band only when its knob moved; skip flat bands.
        for (n, (band, hz)) in [(LOW, 120.0), (MID, 1200.0), (HIGH, 8000.0)]
            .into_iter()
            .enumerate()
        {
            let g = s.get(c, band).clamp(-12.0, 12.0);
            if g != k.eq_key[n] {
                let z = k.eq[n].z;
                k.eq[n] = Bq::new(n as i8 - 1, hz, g, sr);
                k.eq[n].z = z;
                k.eq_key[n] = g;
                k.eq_on[n] = g.abs() > 0.05;
            }
            if k.eq_on[n] {
                for (i, v) in x.iter_mut().enumerate() {
                    k.eq[n].run(v, i);
                }
            }
        }
        let pk = peak(&x[0]).max(peak(&x[1]));
        let t = C as f32 / sr;
        let mut g = 1.0;
        // Gate: knob 0 is off, then -60..-10 dB; opens in ~1 ms, closes over ~150 ms.
        let gk = s.get(c, GATE);
        if gk > 0.0 && c < IN {
            let open = pk > db(-60.0 + 50.0 * gk);
            let tau = if open { 0.001 } else { 0.15 };
            k.gate += (open as u8 as f32 - k.gate) * (1.0 - (-t / tau).exp());
            g = k.gate;
        }
        // Compressor, one knob: threshold 0..-30 dB, ratio 1..4, half makeup.
        let ck = s.get(c, COMP);
        let tau = if pk > k.env { 0.005 } else { 0.12 };
        k.env += (pk - k.env) * (1.0 - (-t / tau).exp());
        if k.env < 1e-9 {
            k.env = 0.0;
        }
        if ck > 0.0 {
            let (thr, r) = (-30.0 * ck, 1.0 + 3.0 * ck);
            let over = (20.0 * k.env.max(1e-9).log10() - thr).max(0.0);
            g *= db(over * (1.0 / r - 1.0) - thr * (1.0 - 1.0 / r) * 0.5);
        }
        if f & MONO != 0 {
            let [l, r] = x;
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let m = (*l + *r) * 0.5;
                (*l, *r) = (m, m);
            }
        }
        let fader = s.get(c, GAIN);
        let v = if silent || fader <= FLOOR {
            0.0
        } else {
            g * db(fader.min(TOP))
        };
        let p = s.get(c, PAN).clamp(-1.0, 1.0);
        for (i, side) in [1.0 - p, 1.0 + p].into_iter().enumerate() {
            let to = v * side.min(1.0);
            ramp(&mut x[i], std::mem::replace(&mut k.gain[i], to), to);
        }
    }
}
