//! Drawings the agent puts beside its answer, picked by name for a few tokens:
//! each is a handful of strokes in space (x right, y up, z towards you, about
//! -1..1) that the beam writes stroke by stroke, then keeps alive: parts move
//! (rays turn, rain falls, the globe spins) and the whole sways in perspective.

use crate::beam::Line;
use std::f32::consts::TAU;

type P = [f32; 3];

/// The names the agent may use (its prompt lists them from here).
pub const NAMES: &str = "sun moon cloud rain snow bolt wind, clock HH:MM, dial 0-1, \
up down, check cross question, heart star note globe pin";

fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<P> {
    let n = ((a1 - a0).abs() / 8.0).ceil().max(2.0) as usize;
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            [cx + r * a.cos(), cy + r * a.sin(), 0.0]
        })
        .collect()
}

fn path(p: &[(f32, f32)]) -> Vec<P> {
    p.iter().map(|&(x, y)| [x, y, 0.0]).collect()
}

/// A ray from the middle at `deg`, from radius `a` to `b`.
fn ray(deg: f32, a: f32, b: f32) -> Vec<P> {
    let (s, c) = deg.to_radians().sin_cos();
    path(&[(c * a, s * a), (c * b, s * b)])
}

fn cloud(y: f32) -> Vec<P> {
    let mut p = arc(-0.55, y - 0.05, 0.25, 270.0, 90.0);
    p.extend(arc(-0.2, y + 0.2, 0.35, 180.0, 30.0));
    p.extend(arc(0.35, y + 0.1, 0.36, 130.0, -45.0));
    p.extend(path(&[(0.6, y - 0.3), (-0.55, y - 0.3)]));
    p
}

/// `n` things falling under a cloud: each gets its place across and how far it has fallen (0..1).
fn fall(n: usize, t: f32, speed: f32, f: impl Fn(f32, f32) -> Vec<Vec<P>>) -> Vec<Vec<P>> {
    (0..n)
        .flat_map(|i| {
            let k = i as f32 / n as f32;
            f(-0.45 + k * 1.0, (t * speed + k * 2.6).fract())
        })
        .collect()
}

/// The strokes of `name` at time `t`; `arg` is what follows the name ("18:22", "0.4").
pub fn draw(name: &str, arg: &str, t: f32) -> Vec<Vec<P>> {
    let num = arg.parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0);
    match name {
        "sun" => std::iter::once(arc(0.0, 0.0, 0.42, 0.0, 360.0))
            .chain((0..8).map(|i| ray(i as f32 * 45.0 + t * 14.0, 0.58, 0.86)))
            .collect(),
        "moon" => {
            let mut p = arc(0.0, 0.0, 0.7, 60.0, 300.0);
            p.extend(arc(0.62, 0.0, 0.663, 246.0, 114.0));
            vec![p]
        }
        "cloud" => vec![cloud(0.0)],
        "rain" => std::iter::once(cloud(0.3))
            .chain(fall(5, t, 0.9, |x, f| {
                let y = -0.1 - f * 0.7;
                vec![path(&[(x, y), (x - 0.06, y - 0.16)])]
            }))
            .collect(),
        "snow" => std::iter::once(cloud(0.3))
            .chain(fall(4, t, 0.35, |x, f| {
                let y = -0.15 - f * 0.65;
                (0..3)
                    .map(|i| {
                        let (s, c) = (i as f32 * 60.0 + f * 200.0).to_radians().sin_cos();
                        path(&[(x - c * 0.07, y - s * 0.07), (x + c * 0.07, y + s * 0.07)])
                    })
                    .collect()
            }))
            .collect(),
        "bolt" => vec![
            cloud(0.3),
            path(&[(0.1, 0.0), (-0.15, -0.4), (0.08, -0.4), (-0.12, -0.9)]),
        ],
        "wind" => (0..3)
            .map(|i| {
                let y = 0.4 - i as f32 * 0.4;
                let mut p: Vec<P> = (0..=24)
                    .map(|j| {
                        let x = -0.9 + j as f32 * 0.06;
                        [x, y + (x * 5.0 - t * 4.0 + i as f32).sin() * 0.07, 0.0]
                    })
                    .collect();
                p.extend(arc(0.54, y + 0.16, 0.16, 270.0, 520.0));
                p
            })
            .collect(),
        "clock" => {
            let (h, m) = arg.split_once(':').unwrap_or(("12", "0"));
            let (h, m) = (h.parse().unwrap_or(12.0f32), m.parse().unwrap_or(0.0f32));
            std::iter::once(arc(0.0, 0.0, 0.85, 0.0, 360.0))
                .chain((0..12).map(|i| ray(i as f32 * 30.0, 0.72, 0.85)))
                .chain([
                    ray(90.0 - (h % 12.0 + m / 60.0) * 30.0, 0.0, 0.45),
                    ray(90.0 - m * 6.0, 0.0, 0.68),
                ])
                .collect()
        }
        "dial" => {
            let at = 225.0 - 270.0 * num;
            std::iter::once(arc(0.0, 0.0, 0.85, 225.0, -45.0))
                .chain((0..=10).map(|i| ray(225.0 - i as f32 * 27.0, 0.74, 0.85)))
                .chain([arc(0.0, 0.0, 0.62, 225.0, at), ray(at, 0.0, 0.62)])
                .collect()
        }
        "up" | "down" => {
            let s = if name == "up" { 1.0 } else { -1.0 };
            vec![
                path(&[(0.0, -0.8 * s), (0.0, 0.8 * s)]),
                path(&[(-0.4, 0.4 * s), (0.0, 0.8 * s), (0.4, 0.4 * s)]),
            ]
        }
        "check" => vec![path(&[(-0.7, 0.0), (-0.2, -0.5), (0.75, 0.6)])],
        "cross" => vec![
            path(&[(-0.6, -0.6), (0.6, 0.6)]),
            path(&[(-0.6, 0.6), (0.6, -0.6)]),
        ],
        "question" => {
            let mut p = arc(0.0, 0.4, 0.38, 180.0, -60.0);
            p.extend(path(&[(0.0, -0.1), (0.0, -0.35)]));
            vec![p, arc(0.0, -0.7, 0.05, 0.0, 360.0)]
        }
        "heart" => vec![
            (0..=48)
                .map(|i| {
                    let a = i as f32 / 48.0 * TAU;
                    [
                        a.sin().powi(3) * 0.8,
                        (13.0 * a.cos()
                            - 5.0 * (2.0 * a).cos()
                            - 2.0 * (3.0 * a).cos()
                            - (4.0 * a).cos())
                            / 20.0,
                        0.0,
                    ]
                })
                .collect(),
        ],
        "star" => vec![
            (0..=10)
                .map(|i| {
                    let (s, c) = (90.0 + i as f32 * 36.0).to_radians().sin_cos();
                    let r = if i % 2 == 0 { 0.85 } else { 0.36 };
                    [c * r, s * r, 0.0]
                })
                .collect(),
        ],
        "note" => vec![
            arc(-0.25, -0.55, 0.22, 0.0, 360.0),
            path(&[(-0.03, -0.55), (-0.03, 0.75), (0.45, 0.5), (0.45, 0.2)]),
        ],
        // A wire globe turning: its edge, three meridians and two parallels.
        "globe" => {
            let r = 0.82;
            let circle = |f: &dyn Fn(f32, f32) -> P| -> Vec<P> {
                (0..=40)
                    .map(|i| {
                        let (s, c) = (i as f32 / 40.0 * TAU).sin_cos();
                        f(s * r, c * r)
                    })
                    .collect()
            };
            std::iter::once(arc(0.0, 0.0, r, 0.0, 360.0))
                .chain((0..3).map(|i| {
                    let (s, c) = (t * 0.6 + i as f32 * TAU / 6.0).sin_cos();
                    circle(&|a, b| [a * c, b, a * s])
                }))
                .chain([0.4f32, -0.4].map(|y| {
                    let k = (1.0 - y * y).sqrt();
                    circle(&|a, b| [a * k, y * r, b * k])
                }))
                .collect()
        }
        "pin" => {
            let mut p = arc(0.0, 0.3, 0.5, -30.0, 210.0);
            p.extend(path(&[(0.0, -0.85), (0.433, 0.05)]));
            vec![p, arc(0.0, 0.3, 0.18, 0.0, 360.0)]
        }
        _ => Vec::new(),
    }
}

/// `strokes` on screen at `(cx, cy)`, `s` px a unit: swaying in perspective
/// (each answer its own way, by `seed`), and only the first `grown` (0..1) of
/// their length, so the beam is seen writing them.
pub fn place(
    strokes: &[Vec<P>],
    t: f32,
    seed: f32,
    at: (f32, f32),
    s: f32,
    grown: f32,
) -> Vec<Line> {
    let (sy, cy) = ((t * 0.7 + seed).sin() * 0.45).sin_cos();
    let (sx, cx) = ((t * 0.5 + seed * 2.0).cos() * 0.18).sin_cos();
    let len = |p: &[P]| -> f32 {
        p.windows(2)
            .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
            .sum()
    };
    let mut left = strokes.iter().map(|p| len(p)).sum::<f32>() * grown;
    let mut out = Vec::new();
    for p in strokes {
        if left <= 0.0 {
            break;
        }
        let keep = (left / len(p).max(1e-3)).min(1.0);
        left -= len(p);
        let n = ((p.len() - 1) as f32 * keep).ceil() as usize + 1;
        out.push(
            p[..n.min(p.len())]
                .iter()
                .map(|&[x, y, z]| {
                    let (x, z) = (x * cy + z * sy, z * cy - x * sy);
                    let (y, z) = (y * cx - z * sx, y * sx + z * cx);
                    let f = 1.0 / (1.0 - z * 0.3);
                    (at.0 + x * f * s, at.1 - y * f * s)
                })
                .collect(),
        );
    }
    out
}
