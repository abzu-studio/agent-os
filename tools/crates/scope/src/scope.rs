//! Scope, voice's whole-screen look, and the one surface with colours, texture
//! and type of its own instead of the theme's: one beam drawing satin shapes over
//! the live desktop, which falls out of focus under a frosted veil. Your voice is a
//! ribbon in the cool end of the beam's opal, and a window you name stays
//! sharp where it stands. The agent thinks as a knot of glass, then the beam
//! draws what it acts on: the window itself when it is on this screen, or an
//! instrument of its own (your monitors, the sound level, the Bluetooth devices
//! around, the song, the busiest programs, its plan). It answers as a second
//! voice under the words it speaks, with a drawing of the answer when it gives one.
//!
//! [`paint`] draws what holds still (the veil, marks, labels, words) once per
//! change; [`shape`] gives the beam's target shape every frame.

use crate::beam::{COOL, Line, WARM, liss, noise, pulse, rect, ring, tint, wave};
use crate::glyph;
use crate::tag::{Word, app, short};
use crate::ui::Phase;
use crate::view::{Data, Kind, Rect, Win};
use ab_glyph::FontVec;
use ink::draw::{Canvas, Rgba, text_width};

/// One tool call: label, seconds it took (or so far), and 0 running, 1 done, 2 failed.
#[derive(Clone, PartialEq)]
pub struct Lane {
    pub label: String,
    pub secs: f32,
    pub state: u8,
}

/// What to show this frame.
#[derive(Clone)]
pub struct Look<'a> {
    pub phase: Phase,
    /// Seconds since the phase began, and since the view (the current tool) began.
    pub t: f32,
    pub act_t: f32,
    /// Seconds since voice opened: the beam's own clock, never reset.
    pub clock: f32,
    /// Loudness history, newest last (yours while listening, the agent's while speaking).
    pub wave: &'a [f32],
    pub words: &'a [Word],
    /// The monitor voice is on, and the focused window there.
    pub home: Option<&'a Rect>,
    pub focus: Option<&'a (String, Rect)>,
    /// This request's own number, and how busy the agent is right now (0..1).
    pub seed: f32,
    pub energy: f32,
    pub caption: &'a str,
    /// How much of the caption has been spoken (0..1).
    pub said: f32,
    pub lanes: &'a [Lane],
    pub kind: Kind,
    /// The view's reading when the tool started, and the latest one.
    pub first: Option<&'a Data>,
    pub data: Option<&'a Data>,
    /// Recent shares of the busiest programs, for their traces.
    pub hist: &'a [(String, Vec<f32>)],
    /// What the tool targets (a device name).
    pub target: &'a str,
    pub toggle: bool,
}

/// Voice's own colours (the one surface that doesn't wear the theme): a deep
/// veil, white type, and the cool and warm ends of the beam's opal.
#[derive(Clone, Copy)]
pub struct Pal {
    pub ink: Rgba,
    pub accent: Rgba,
    pub signal: Rgba,
    pub red: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    /// More contrast is on: the desktop is covered, not veiled.
    pub solid: bool,
}

impl Pal {
    pub fn load() -> Pal {
        let c = |v: [f32; 3]| Rgba(v[0], v[1], v[2], 1.0);
        Pal {
            ink: Rgba(0.075, 0.075, 0.09, 1.0),
            accent: c(tint(COOL, 0.25, 0.0)),
            signal: c(tint(WARM, 0.2, 0.0)),
            red: c(tint(WARM, 0.5, 1.0)),
            text: Rgba(0.97, 0.97, 1.0, 1.0),
            dim: Rgba(0.66, 0.68, 0.82, 1.0),
            solid: ink::a11y::A11y::load().contrast,
        }
    }
}

/// The stretch of the opal the beam is lit in at `phase`, and how red (0..1).
pub fn tone(phase: Phase) -> [f32; 3] {
    let (s, err) = match phase {
        Phase::Listen | Phase::Hear => (crate::beam::COOL, 0.0),
        Phase::Think => (crate::beam::THINK, 0.0),
        Phase::Act => (crate::beam::ACT, 0.0),
        Phase::Speak => (crate::beam::WARM, 0.0),
        Phase::Error => (crate::beam::WARM, 1.0),
    };
    [s.0, s.1, err]
}

fn a(c: Rgba, k: f32) -> Rgba {
    Rgba(c.0, c.1, c.2, c.3 * k)
}

/// The window the agent acts on, where it stands on this screen, when it shows
/// here: the beam then draws on the window itself.
fn stage<'a>(l: &Look<'a>) -> Option<(Rect, &'a Win)> {
    let (Kind::Map, Some(Data::Map(mons, wins, target)), Some(home)) = (l.kind, l.data, l.home)
    else {
        return None;
    };
    let win = wins.iter().find(|x| &x.addr == target)?;
    let r = win.r.local(home);
    (mons.iter().any(|m| m.r == *home && m.ws == win.ws)
        && r.x < home.w
        && r.y < home.h
        && r.x + r.w > 0.0
        && r.y + r.h > 0.0)
        .then_some((r, win))
}

/// How far the desktop dims (0..1): lightly while it is the subject, deeply
/// under an instrument of the beam's own.
pub fn dim(l: &Look, pal: &Pal) -> f32 {
    let own = l.phase == Phase::Error
        || matches!(l.phase, Phase::Think | Phase::Act | Phase::Speak)
            && match l.kind {
                Kind::Plan => !l.lanes.is_empty(),
                Kind::Map => l.data.is_some() && stage(l).is_none(),
                _ => true,
            };
    if pal.solid {
        0.96
    } else if own {
        0.7
    } else {
        0.5
    }
}

/// Where an answer's picture goes: the drawing's middle and size, where its
/// figure is written, and the bars (left, first row, full length) and their step.
struct Show {
    glyph: (f32, f32),
    size: f32,
    text: (f32, f32),
    bars: (f32, f32, f32),
    step: f32,
}

impl Show {
    fn of(l: &Look, w: f32, h: f32) -> Show {
        let Some(Data::Show {
            glyph,
            value,
            label,
            items,
        }) = l.data
        else {
            unreachable!()
        };
        let (pic, text) = (!glyph.0.is_empty(), !value.is_empty() || !label.is_empty());
        // The drawing and its figure side by side, higher up when bars follow.
        let cy = if items.is_empty() { h * 0.43 } else { h * 0.3 };
        let size = if items.is_empty() { h * 0.17 } else { h * 0.12 };
        let cx = if pic && text {
            w * 0.5 - size * 1.3
        } else {
            w * 0.5
        };
        Show {
            glyph: (cx, cy),
            size,
            text: (if pic { cx + size * 1.5 } else { w * 0.5 }, cy),
            bars: (w * 0.38, h * 0.52, w * 0.26),
            step: h * 0.042,
        }
    }
}

/// Springs `track` to `goal` (a rect), landing at once the first time.
fn glide(track: &mut [ink::Spring; 5], goal: [f32; 4], dt: f32) {
    let first = track[4].x == 0.0;
    for (s, g) in track.iter_mut().zip(goal) {
        if first {
            s.x = g;
        }
        s.step(g, 9.0, 1.0, dt);
    }
    track[4].x = 1.0;
}

/// Where a view's things go on a `w`x`h` screen: the bounding box of the
/// monitors fitted into the middle of the screen.
fn fit(
    rs: impl Iterator<Item = (f32, f32, f32, f32)> + Clone,
    w: f32,
    h: f32,
) -> impl Fn(f32, f32) -> (f32, f32) {
    let (x0, y0, x1, y1) = rs.fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, r| {
        (
            b.0.min(r.0),
            b.1.min(r.1),
            b.2.max(r.0 + r.2),
            b.3.max(r.1 + r.3),
        )
    });
    let (aw, ah) = (w * 0.76, h * 0.46);
    let s = (aw / (x1 - x0).max(1.0)).min(ah / (y1 - y0).max(1.0));
    let (ox, oy) = (
        w / 2.0 - (x1 - x0) * s / 2.0,
        h * 0.49 - (y1 - y0) * s / 2.0,
    );
    move |x, y| (ox + (x - x0) * s, oy + (y - y0) * s)
}

/// The share of a playing song, a seeded set of bars.
fn bars(title: &str) -> Vec<f32> {
    let seed = title
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) as f32
        * 0.001;
    (0..96)
        .map(|i| 0.15 + 0.85 * noise(i as f32 * 0.37 + seed) * noise(i as f32 * 0.11 + seed * 3.0))
        .collect()
}

/// The beam's shape this frame (screen units, `w`x`h`) and an identity: when it
/// changes, the beam morphs.
pub fn shape(l: &Look, w: f32, h: f32, track: &mut [ink::Spring; 5], dt: f32) -> (Vec<Line>, u64) {
    let t = l.clock;
    let wv = |age: f32| {
        let i = (age * 60.0) as usize;
        l.wave.iter().rev().nth(i).copied().unwrap_or(0.0)
    };
    // A voice: the trace and its mirror, one closed ribbon the beam fills.
    let voice = |y: f32, amp: f32, x0: f32, x1: f32| {
        let mut a = wave(t, wv, y, amp, x0, x1);
        a.extend(wave(t, wv, y, -amp, x0, x1).into_iter().rev());
        a.push(a[0]);
        a
    };
    match l.phase {
        Phase::Listen => (vec![voice(h * 0.56, h * 0.22, w * 0.04, w * 0.96)], 1),
        Phase::Hear => {
            let k = (1.0 - l.t * 2.0).clamp(0.08, 1.0);
            (vec![voice(h * 0.56, h * 0.22 * k, w * 0.04, w * 0.96)], 1)
        }
        Phase::Error => {
            let s = (-l.t * 2.0).exp();
            let line = (0..=120)
                .map(|i| {
                    let f = i as f32 / 120.0;
                    (
                        w * (0.04 + 0.92 * f),
                        h * 0.56 - s * h * 0.2 * (-(f - 0.5) * (f - 0.5) * 900.0).exp(),
                    )
                })
                .collect();
            (vec![line], 9)
        }
        Phase::Think | Phase::Act | Phase::Speak => {
            let mut lines = view(l, w, h, track, dt);
            // (With what you named up already, the agent thinks behind it.)
            if l.phase == Phase::Think && lines.is_empty() {
                let knot = liss(t, (w * 0.5, h * 0.53), h * 0.22, l.seed, l.energy);
                return (vec![knot], 2);
            }
            let id = 10 + l.kind as u64 + 40 * stage(l).is_some() as u64;
            if l.phase == Phase::Speak {
                if lines.is_empty() {
                    // A plain answer: the voice under the words.
                    lines.push(voice(h * 0.6, h * 0.2, w * 0.08, w * 0.92));
                } else if !matches!(l.kind, Kind::Level | Kind::Radar) {
                    // (The level's own wave is the sound already; the radar fills the middle.)
                    lines.push(voice(h * 0.87, h * 0.045, w * 0.25, w * 0.75));
                }
            }
            let id = id
                + match l.data {
                    Some(Data::Media(title, ..)) => {
                        title.len() as u64 * 100 + title.bytes().map(u64::from).sum::<u64>() * 7
                    }
                    Some(Data::Radar(_, d))
                        if d.iter().any(|d| d.connected && same(&d.name, l.target)) =>
                    {
                        50
                    }
                    _ => 0,
                };
            (lines, id)
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    !b.is_empty() && a.to_lowercase().contains(&b.to_lowercase())
}

/// The view's lines (empty for a plain answer with no tool).
fn view(l: &Look, w: f32, h: f32, track: &mut [ink::Spring; 5], dt: f32) -> Vec<Line> {
    let t = l.clock;
    let here = stage(l);
    match (l.kind, l.data) {
        // On this screen: the window itself, and a line scanning it while the tool runs.
        (Kind::Map, _) if here.is_some() => {
            let r = here.unwrap().0;
            glide(track, [r.x, r.y, r.w, r.h], dt);
            let (x, y, ww, hh) = (track[0].x, track[1].x, track[2].x, track[3].x);
            // Two strokes, so the window itself stays clear of the beam's glass.
            let (x1, y1) = (x + ww, y + hh);
            let mut out = vec![
                vec![(x, y), (x1, y), (x1, y1)],
                vec![(x1, y1), (x, y1), (x, y)],
            ];
            if l.phase == Phase::Act {
                let sy = y + hh * (l.act_t * 0.8).fract();
                out.push(vec![(x, sy), (x + ww, sy)]);
            }
            out
        }
        (Kind::Map, Some(Data::Map(mons, wins, target))) if !mons.is_empty() => {
            let at = fit(mons.iter().map(|m| (m.r.x, m.r.y, m.r.w, m.r.h)), w, h);
            let mut out: Vec<Line> = mons
                .iter()
                .map(|m| {
                    let (x, y) = at(m.r.x, m.r.y);
                    let (x2, y2) = at(m.r.x + m.r.w, m.r.y + m.r.h);
                    rect(x, y, x2 - x, y2 - y)
                })
                .collect();
            // The window it acts on, sliding to where Hyprland has it now; to the
            // middle of its monitor and shrinking if its workspace isn't shown.
            if let Some(win) = wins.iter().find(|x| &x.addr == target) {
                let shown = mons.iter().find(|m| m.ws == win.ws);
                let (x, y) = at(win.r.x, win.r.y);
                let (x2, y2) = at(win.r.x + win.r.w, win.r.y + win.r.h);
                let goal = if shown.is_some() {
                    [x, y, x2 - x, y2 - y]
                } else {
                    let m = mons
                        .iter()
                        .find(|m| m.r.x <= win.r.x && win.r.x < m.r.x + m.r.w)
                        .unwrap_or(&mons[0]);
                    let (cx, cy) = at(m.r.x + m.r.w / 2.0, m.r.y + m.r.h / 2.0);
                    [cx, cy, 0.0, 0.0]
                };
                glide(track, goal, dt);
                let lift = (track[0].v.abs() + track[1].v.abs()).min(h * 2.0) * 0.04;
                out.push(rect(track[0].x, track[1].x - lift, track[2].x, track[3].x));
            }
            out
        }
        (Kind::Level, Some(Data::Level(now, _))) => {
            let s = &mut track[0];
            if s.x == 0.0 {
                s.x = *now;
            }
            s.step(*now, 7.0, 1.0, dt);
            let lv = s.x.min(1.5);
            let (y0, amp) = (h * 0.52, h * 0.36);
            vec![
                (0..=300)
                    .map(|i| {
                        let f = i as f32 / 300.0;
                        let v = (f * 31.0 + t * 13.0).sin() * 0.5
                            + (f * 73.0 - t * 21.0).sin() * 0.3
                            + (noise(f * 120.0 + t * 30.0) - 0.5) * 0.6;
                        (
                            w * (0.06 + 0.82 * f),
                            y0 - amp * lv * v * (0.75 + 0.25 * noise(t * 4.0 + f * 3.0)),
                        )
                    })
                    .collect(),
            ]
        }
        (Kind::Media, Some(Data::Media(title, _, playing))) => {
            let (x0, x1, y0, amp) = (w * 0.12, w * 0.88, h * 0.56, h * 0.26);
            let b = bars(title);
            let n = b.len();
            let mut out: Vec<Line> = b
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let x = x0 + (x1 - x0) * i as f32 / n as f32;
                    let k = if *playing {
                        0.85 + 0.15 * (t * 9.0 + i as f32).sin()
                    } else {
                        1.0
                    };
                    vec![(x, y0 - v * amp * k), (x, y0 + v * amp * 0.35 * k)]
                })
                .collect();
            let p = x0 + (x1 - x0) * ((l.act_t * 0.01) % 1.0);
            out.push(vec![(p, y0 - amp - 14.0), (p, y0 + amp * 0.45)]);
            out
        }
        (Kind::Radar, Some(Data::Radar(_, devs))) => {
            let (cx, cy, r) = (w * 0.5, h * 0.52, h * 0.3);
            if devs.iter().any(|d| d.connected && same(&d.name, l.target)) {
                let (ax, bx, y) = (w * 0.2, w * 0.66, h * 0.52);
                let u = h / 576.0;
                let mut link = vec![(ax + 80.0 * u, y)];
                for i in 0..14 {
                    let (f0, f1) = (i as f32 / 14.0, (i + 1) as f32 / 14.0);
                    let span = bx - 10.0 * u - ax - 80.0 * u;
                    let (x0, x1) = (ax + 80.0 * u + span * f0, ax + 80.0 * u + span * f1);
                    let hi = if (i + (t * 8.0) as i32) % 3 == 0 {
                        -18.0 * u
                    } else {
                        0.0
                    };
                    link.extend([(x0, y + hi), (x1, y + hi), (x1, y)]);
                }
                return vec![
                    rect(ax - 40.0 * u, y - 30.0 * u, 120.0 * u, 60.0 * u),
                    link,
                    rect(bx - 10.0 * u, y - 30.0 * u, 160.0 * u, 60.0 * u),
                ];
            }
            let mut out: Vec<Line> = [0.33, 0.66, 1.0]
                .iter()
                .map(|s| ring(cx, cy, r * s))
                .collect();
            // The sweep: its trail paints the wedge behind it.
            for k in 0..3 {
                let ang = t * 2.4 - k as f32 * 0.014;
                out.push(vec![(cx, cy), (cx + ang.cos() * r, cy + ang.sin() * r)]);
            }
            out
        }
        (Kind::Procs, Some(Data::Procs(_))) => {
            let (x0, x1) = (w * 0.36, w * 0.8);
            l.hist
                .iter()
                .enumerate()
                .map(|(i, (_, v))| {
                    let y = h * 0.30 + i as f32 * h * 0.13 + h * 0.05;
                    let n = v.len().max(2);
                    (0..=120)
                        .map(|j| {
                            let f = j as f32 / 120.0;
                            let p = f * (n - 1) as f32;
                            let (a, fr) = (p as usize, p.fract());
                            let val = v[a.min(v.len() - 1)]
                                + (v[(a + 1).min(v.len() - 1)] - v[a.min(v.len() - 1)]) * fr;
                            let jitter =
                                1.0 + 0.08 * (noise(f * 30.0 - t * 3.0 + i as f32 * 9.0) - 0.5);
                            (
                                x0 + (x1 - x0) * f,
                                y - (val * jitter / 0.5).min(1.0) * h * 0.09,
                            )
                        })
                        .collect()
                })
                .collect()
        }
        // The agent's drawing for this answer, written stroke by stroke, breathing
        // with its voice; under it, the numbers it compares as bars growing out.
        (
            Kind::Show,
            Some(Data::Show {
                glyph: g,
                value,
                label,
                items,
            }),
        ) => {
            let lay = Show::of(l, w, h);
            let grow = crate::beam::ease(l.act_t / 0.9);
            let loud = l.wave.last().copied().unwrap_or(0.0);
            let size = lay.size * (1.0 + loud * 0.07);
            let mut out = glyph::place(
                &glyph::draw(&g.0, &g.1, t),
                t,
                l.seed,
                lay.glyph,
                size,
                grow,
            );
            if out.is_empty() && items.is_empty() {
                // A figure with no drawing: the beam rings it.
                let chars = |s: &str, k: f32| s.chars().count() as f32 * h * k;
                let wide = chars(value, 0.024).max(chars(label, 0.007)) + h * 0.04;
                let mut r = ring(lay.glyph.0, lay.glyph.1, wide.max(size * 0.9));
                r.truncate(((r.len() as f32 * grow) as usize).max(2));
                out.push(r);
            }
            // Bars over the range the numbers span, so their difference shows.
            let (lo, hi) = items
                .iter()
                .fold((f32::MAX, f32::MIN), |m, i| (m.0.min(i.1), m.1.max(i.1)));
            for (i, it) in items.iter().enumerate() {
                let y = lay.bars.1 + i as f32 * lay.step;
                let k = 0.25 + 0.75 * (it.1 - lo) / (hi - lo).max(1e-3);
                out.push(rect(
                    lay.bars.0,
                    y - lay.step * 0.36,
                    lay.bars.2 * if hi > lo { k } else { 1.0 } * grow,
                    lay.step * 0.36,
                ));
            }
            out
        }
        (Kind::Plan, _) | (_, None) if !l.lanes.is_empty() => {
            let mut out = vec![liss(t, (w * 0.17, h * 0.47), h * 0.15, l.seed, l.energy)];
            let (x0, x1) = (w * 0.33, w * 0.94);
            for (i, ln) in l.lanes.iter().rev().take(5).rev().enumerate() {
                let y = h * 0.30 + i as f32 * h * 0.12 + h * 0.035;
                let on = if ln.state == 0 {
                    let p = (l.act_t * 0.35).fract();
                    (p * 0.8, p * 0.8 + 0.12)
                } else {
                    (0.05, 0.6)
                };
                out.push(pulse(x0, y, x1 - x0, h * 0.03, on));
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Draw what holds still this frame into `c` (`s` px a logical unit), and a key
/// that changes whenever it would draw something else.
pub fn key(l: &Look) -> String {
    let words: String = l
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let lanes: String = l
        .lanes
        .iter()
        .map(|x| {
            format!(
                "{}{}{:.1}",
                x.label,
                x.state,
                if x.state == 0 { 0.0 } else { x.secs }
            )
        })
        .collect();
    let said = if l.phase == Phase::Speak {
        (l.said * l.caption.split_whitespace().count() as f32).ceil() as usize
    } else {
        0
    };
    let data = match l.data {
        Some(Data::Map(m, w, _)) => format!(
            "{}{:?}",
            m.len(),
            w.iter()
                .map(|w| (w.r.x as i32 / 8, w.r.y as i32 / 8, w.r.w as i32 / 8, w.ws))
                .collect::<Vec<_>>()
        ),
        Some(Data::Level(v, m)) => format!("{:.2}{m}", v),
        Some(Data::Procs(p)) => p
            .iter()
            .map(|p| format!("{}{:.0}", p.0, p.1 * 100.0))
            .collect(),
        Some(d) => format!("{d:?}"),
        None => String::new(),
    };
    format!(
        "{:?}|{words}|{lanes}|{said}|{}|{data}|{:?}|{}",
        l.phase,
        l.caption,
        l.kind,
        (l.t as u32).min(99) * (l.phase == Phase::Listen) as u32
    )
}

struct P<'c, 'b> {
    pal: Pal,
    c: &'c mut Canvas<'b>,
    f: &'c FontVec,
    u: f32,
}

impl P<'_, '_> {
    /// A small label, in sentence case.
    fn caps(&mut self, t: &str, x: f32, y: f32, size: f32, col: Rgba, align: f32) -> f32 {
        let mut ch = t.chars();
        let t: String = ch
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(ch)
            .collect();
        self.text(&t, x, y, size * 1.25, col, align)
    }
    /// A pill of glass around `t` (centred on `x`, `y` when `align` is 0.5), with
    /// a dot of `dot` before it.
    fn pill(&mut self, t: &str, x: f32, y: f32, size: f32, dot: Option<Rgba>, align: f32) {
        let u = self.u;
        let (tw, hh) = (text_width(self.f, size * u, t), size * u * 2.3);
        let lead = if dot.is_some() { size * u * 1.1 } else { 0.0 };
        let w = tw + lead + size * u * 2.2;
        let x0 = x - w * align;
        round(
            self.c,
            (x0, y - hh / 2.0, w, hh),
            hh / 2.0,
            a(self.pal.ink, 0.6),
            u,
        );
        if let Some(d) = dot {
            let r = size * u * 0.32;
            let cx = x0 + size * u * 1.1 + r;
            round(self.c, (cx - r, y - r, r * 2.0, r * 2.0), r, d, 0.0);
        }
        self.c.text(
            self.f,
            size * u,
            x0 + size * u * 1.1 + lead,
            y,
            t,
            a(self.pal.text, 0.92),
        );
    }
    fn text(&mut self, t: &str, x: f32, y: f32, size: f32, col: Rgba, align: f32) -> f32 {
        let sz = size * self.u;
        let w = text_width(self.f, sz, t);
        self.c.text(self.f, sz, x - w * align, y, t, col);
        w
    }
    fn dash(&mut self, x: f32, y: f32, w: f32, col: Rgba) {
        let mut p = x;
        while p < x + w {
            self.c
                .solid(p, y, (6.0 * self.u).min(x + w - p), self.u.max(1.0), col);
            p += 11.0 * self.u;
        }
    }
}

/// A rounded slab of `fill` laid over the picture (`r` its corner radius), with
/// a hairline rim `rim` pixels wide lighter than it.
fn round(c: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), r: f32, fill: Rgba, rim: f32) {
    let (x0, y0) = (x.floor().max(0.0) as usize, y.floor().max(0.0) as usize);
    let (x1, y1) = (
        ((x + w).ceil() as usize).min(c.w),
        ((y + h).ceil() as usize).min(c.h),
    );
    let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
    let stride = c.w;
    let px = c.buf.as_chunks_mut::<4>().0;
    for py in y0..y1 {
        for pxx in x0..x1 {
            // Distance inside the rounded box (negative outside).
            let dx = ((pxx as f32 + 0.5 - cx).abs() - hw).max(0.0);
            let dy = ((py as f32 + 0.5 - cy).abs() - hh).max(0.0);
            let d = r - dx.hypot(dy);
            let cov = (d + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let edge = if rim > 0.0 {
                (1.0 - (d - rim).max(0.0)).clamp(0.0, 1.0) * 0.14
            } else {
                0.0
            };
            let al = (fill.3 + edge).min(1.0) * cov;
            let lift = |v: f32| v + (1.0 - v) * edge;
            let src = [lift(fill.2), lift(fill.1), lift(fill.0)];
            let dst = &mut px[py * stride + pxx];
            for k in 0..3 {
                dst[k] = (src[k] * al * 255.0 + dst[k] as f32 * (1.0 - al)) as u8;
            }
            dst[3] = (al * 255.0 + dst[3] as f32 * (1.0 - al)) as u8;
        }
    }
}

/// Rounded corners of `col` around a box: a window held, not boxed in.
fn corners(c: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), u: f32, col: Rgba) {
    let (r, len, th) = (10.0 * u, 26.0 * u, 2.0 * u.max(1.0));
    let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
    let stride = c.w;
    let (cw, chh) = (c.w as f32, c.h as f32);
    let px = c.buf.as_chunks_mut::<4>().0;
    for (bx, by) in [
        (x, y),
        (x + w - len, y),
        (x, y + h - len),
        (x + w - len, y + h - len),
    ] {
        let (x0, y0) = ((bx - th).max(0.0) as usize, (by - th).max(0.0) as usize);
        let (x1, y1) = (
            (bx + len + th).clamp(0.0, cw) as usize,
            (by + len + th).clamp(0.0, chh) as usize,
        );
        for py in y0..y1 {
            for pxx in x0..x1 {
                let dx = ((pxx as f32 + 0.5 - cx).abs() - hw).max(0.0);
                let dy = ((py as f32 + 0.5 - cy).abs() - hh).max(0.0);
                let inside = ((pxx as f32 + 0.5 - cx).abs() - w / 2.0)
                    .max((py as f32 + 0.5 - cy).abs() - h / 2.0);
                let d = if dx > 0.0 || dy > 0.0 {
                    dx.hypot(dy) - r
                } else {
                    inside
                };
                let al = (th / 2.0 + 0.5 - d.abs()).clamp(0.0, 1.0) * col.3;
                if al <= 0.0 {
                    continue;
                }
                let dst = &mut px[py * stride + pxx];
                let src = [col.2, col.1, col.0];
                for k in 0..3 {
                    dst[k] = (src[k] * al * 255.0 + dst[k] as f32 * (1.0 - al)) as u8;
                }
                dst[3] = (al * 255.0 + dst[3] as f32 * (1.0 - al)) as u8;
            }
        }
    }
}

/// A window marked where it stands: how much of the veil it keeps, the
/// colour of its corners (none: the beam is its border) and its label.
struct Mark {
    r: Rect,
    keep: f32,
    ticks: Option<Rgba>,
    label: String,
}

/// The windows this moment is about, in canvas pixels (`s` a logical pixel).
fn marks(l: &Look, pal: &Pal, s: f32) -> Vec<Mark> {
    let px = |r: Rect| Rect {
        x: r.x * s,
        y: r.y * s,
        w: r.w * s,
        h: r.h * s,
    };
    let mut out: Vec<Mark> = Vec::new();
    if let Some((r, win)) = stage(l).filter(|_| l.phase != Phase::Error) {
        out.push(Mark {
            r: px(r),
            keep: 0.12,
            ticks: None,
            label: format!("{}  ·  WS {}", app(&win.class), win.ws),
        });
    }
    // What you named, then where you are.
    if matches!(l.phase, Phase::Listen | Phase::Hear | Phase::Think) {
        for wd in l.words {
            if let (Some((_, detail)), Some(r)) = (&wd.tag, wd.at)
                && out.iter().all(|m| m.r != px(r))
            {
                out.push(Mark {
                    r: px(r),
                    keep: 0.12,
                    ticks: Some(pal.accent),
                    label: detail.clone(),
                });
            }
        }
        if let Some((name, r)) = l.focus.filter(|f| out.iter().all(|m| m.r != px(f.1))) {
            out.push(Mark {
                r: px(*r),
                keep: 1.0,
                ticks: None,
                label: format!("Here  ·  {name}"),
            });
        }
    }
    out
}

/// The answer as far as it has been spoken (an error whole): its lines, the
/// height of the first and the type size.
fn answer(f: &FontVec, l: &Look, w: f32, h: f32, u: f32) -> Option<(Vec<String>, f32, f32)> {
    if !matches!(l.phase, Phase::Speak | Phase::Error) || l.caption.is_empty() {
        return None;
    }
    let n = if l.phase == Phase::Speak {
        (l.said * l.caption.split_whitespace().count() as f32).ceil() as usize
    } else {
        usize::MAX
    };
    let text: Vec<&str> = l.caption.split_whitespace().take(n.max(1)).collect();
    let plain = l.kind == Kind::Plan && l.lanes.is_empty() || l.phase == Phase::Error;
    let pt = if plain { 34.0 } else { 26.0 };
    // The last lines of it, so a long answer never reaches the beam.
    let mut lines = wrap(f, pt * u, &text.join(" "), w * 0.7);
    lines.drain(..lines.len().saturating_sub(if plain { 3 } else { 2 }));
    // Above the picture when it is alone or the view fills the bottom (the level's
    // meter), growing down; else over the voice (under the radar, which has none),
    // growing up.
    let top = plain || l.kind == Kind::Level;
    let y0 = if top {
        h * 0.2
    } else {
        h * if l.kind == Kind::Radar { 0.9 } else { 0.79 }
            - (lines.len() as f32 - 1.0) * pt * u * 1.4
    };
    Some((lines, y0, pt))
}

/// The veil over the desktop: `dim` of the ink, deeper towards the edges and in
/// soft `bands` behind text, lit in the middle by the moment's colour `light`, and
/// thin over the marked windows (thin enough that the compositor's blur, which
/// skips nearly clear pixels, leaves them sharp).
fn veil(
    c: &mut Canvas,
    pal: &Pal,
    dim: f32,
    light: [f32; 3],
    bands: &[(f32, f32)],
    marks: &[Mark],
    u: f32,
) {
    // Smooth, so worked out once for every CELL pixels across.
    const CELL: usize = 8;
    let (w, h) = (c.w, c.h as f32);
    let ink = [pal.ink.2, pal.ink.1, pal.ink.0];
    let px = |al: f32, lit: f32| {
        let ch = |i: usize| ((ink[i] + (light[2 - i] - ink[i]) * lit) * al * 255.0) as u8;
        [ch(0), ch(1), ch(2), (al * 255.0) as u8]
    };
    let cols: Vec<(f32, f32)> = (0..w.div_ceil(CELL))
        .map(|i| {
            let x = (i * CELL) as f32 / w as f32 - 0.5;
            (x * x * 0.55, (-x * x / 0.11).exp())
        })
        .collect();
    for (y, row) in c.buf.chunks_exact_mut(w * 4).enumerate() {
        let y = y as f32;
        let band = bands
            .iter()
            .map(|b| 1.0 - crate::beam::ease((b.0 - y).max(y - b.1) / (40.0 * u)))
            .fold(0.0, f32::max)
            * 0.86;
        let fy = y / h - 0.5;
        let (vy, ly) = (fy * fy * 0.55, (-fy * fy / 0.09).exp() * 0.16);
        let row = row.as_chunks_mut::<4>().0;
        if pal.solid {
            row.fill(px(dim, 0.0));
            continue;
        }
        for (cell, (vx, lx)) in row.chunks_mut(CELL).zip(&cols) {
            cell.fill(px((dim + vx + vy).min(0.97).max(band), ly * lx));
        }
        for m in marks.iter().filter(|m| y >= m.r.y && y < m.r.y + m.r.h) {
            let x = |v: f32| (v.max(0.0) as usize).min(w);
            row[x(m.r.x)..x(m.r.x + m.r.w)].fill(px((dim * m.keep).max(band), 0.0));
        }
    }
}

/// The still parts: the veil, the marked windows, what voice is doing, your
/// words, the plan, the view's labels, the answer.
pub fn paint(c: &mut Canvas, f: &FontVec, l: &Look, pal: &Pal, s: f32, dim: f32) {
    let (w, h) = (c.w as f32, c.h as f32);
    let u = h / 576.0;
    let said = answer(f, l, w, h, u);
    let listening = matches!(l.phase, Phase::Listen | Phase::Hear);
    let marks = if pal.solid {
        Vec::new()
    } else {
        marks(l, pal, s)
    };
    // Text sits on soft bands, your words reaching up to the top edge and the
    // answer down to the bottom one.
    let mut bands = Vec::new();
    if !l.words.is_empty() && !matches!(l.phase, Phase::Speak | Phase::Error) {
        bands.push((
            0.0,
            h * if listening { 0.17 } else { 0.1 } + if listening { 62.0 } else { 14.0 } * u,
        ));
    }
    if let Some((lines, y0, pt)) = &said {
        let end = y0 + (lines.len() as f32 - 1.0) * pt * u * 1.4 + pt * u;
        bands.push(if *y0 < h / 2.0 {
            (0.0, end)
        } else {
            (y0 - pt * u, h)
        });
    }
    let [lo, hi, err] = tone(l.phase);
    let hue = |k: f32| {
        let c = tint((lo, hi), k, err);
        Rgba(c[0], c[1], c[2], 1.0)
    };
    veil(c, pal, dim, tint((lo, hi), 0.5, err), &bands, &marks, u);
    let mut p = P { pal: *pal, c, f, u };
    for m in &marks {
        if let Some(col) = m.ticks {
            let g = 4.0 * u;
            corners(
                p.c,
                (m.r.x - g, m.r.y - g, m.r.w + 2.0 * g, m.r.h + 2.0 * g),
                u,
                col,
            );
        }
        // Its name in a pill, inside its bottom left corner, clear of the status.
        p.pill(
            &m.label,
            m.r.x.max(0.0) + 18.0 * u,
            (m.r.y + m.r.h - 26.0 * u).min(h - 70.0 * u),
            9.5,
            Some(m.ticks.unwrap_or(hue(0.5))),
            0.0,
        );
    }
    let agent = !listening;
    // What voice is doing, and the key that changes it.
    let label = match l.phase {
        Phase::Listen => "Listening",
        Phase::Hear => "Hearing",
        Phase::Think => "Thinking",
        Phase::Act => "Working",
        Phase::Speak => "Speaking",
        Phase::Error => "Error",
    };
    let hint = match l.phase {
        Phase::Listen if l.toggle => "tap Super+Space to send",
        Phase::Listen => "release to send",
        Phase::Speak | Phase::Error => "Super+Space to reply",
        _ => "Super+Space to interrupt",
    };
    p.pill(
        &format!("{label}   ·   {hint}"),
        w / 2.0,
        h - 26.0 * u,
        11.0,
        Some(hue(0.5)),
        0.5,
    );
    // The last tool call, while a view of its own fills the middle.
    if matches!(l.phase, Phase::Act | Phase::Speak) && !l.lanes.is_empty() && l.kind != Kind::Plan {
        let ln = l.lanes.last().unwrap();
        p.pill(
            &format!("{}   ·   {}", short(&ln.label, 34), state(ln)),
            w - 30.0 * u,
            36.0 * u,
            10.0,
            Some(if ln.state == 2 { pal.red } else { hue(0.8) }),
            1.0,
        );
    }
    // Your words: big while you talk, then small above the agent's work.
    if !l.words.is_empty() && l.phase != Phase::Speak && l.phase != Phase::Error {
        let big = listening;
        let size = if big { 38.0 } else { 15.0 } * u;
        let y = if big { h * 0.17 } else { h * 0.1 };
        let gap = text_width(f, size, " ");
        // The latest words that fit in 80% of the width.
        let mut shown: Vec<&Word> = Vec::new();
        let mut tw = 0.0;
        for wd in l.words.iter().rev() {
            let ww = text_width(f, size, &wd.text) + gap;
            if tw + ww > w * 0.8 {
                break;
            }
            tw += ww;
            shown.push(wd);
        }
        shown.reverse();
        let mut x = w / 2.0 - (tw - gap) / 2.0;
        let al = if big { 1.0 } else { 0.6 };
        for wd in shown {
            let ww = text_width(f, size, &wd.text);
            // What a word names is held in a soft slab of the voice's colour.
            if wd.tag.is_some() {
                let pad = size * 0.22;
                round(
                    p.c,
                    (x - pad, y - size * 0.62, ww + 2.0 * pad, size * 1.24),
                    size * 0.3,
                    a(pal.accent, 0.2 * al),
                    if big { u } else { 0.0 },
                );
            }
            p.c.text(f, size, x, y, &wd.text, a(pal.text, al));
            if let (Some((kind, detail)), true) = (&wd.tag, big) {
                let ty = y + size * 0.95;
                p.caps(&kind.to_lowercase(), x + ww / 2.0, ty, 9.0, pal.accent, 0.5);
                if !detail.is_empty() {
                    p.text(detail, x + ww / 2.0, ty + 15.0 * u, 9.5, pal.dim, 0.5);
                }
            }
            x += ww + gap;
        }
    }
    // The view's labels.
    if agent && l.phase != Phase::Error {
        labels(&mut p, l, pal, w, h);
    }
    // The answer, word by word as it is spoken; an error as it is.
    if let Some((lines, y0, pt)) = said {
        let size = pt * u;
        let col = if l.phase == Phase::Error {
            pal.red
        } else {
            pal.text
        };
        let mut end = (0.0, 0.0);
        for (i, line) in lines.iter().enumerate() {
            let y = y0 + i as f32 * size * 1.4;
            let lw = p.text(line, w / 2.0, y, pt, col, 0.5);
            end = (w / 2.0 + lw / 2.0, y);
        }
        // A point of light where the voice has got to.
        if l.phase == Phase::Speak {
            let r = size * 0.2;
            round(
                p.c,
                (end.0 + size * 0.35, end.1 - r, r * 2.0, r * 2.0),
                r,
                hue(0.7),
                0.0,
            );
        }
    }
}

fn state(ln: &Lane) -> String {
    match ln.state {
        0 => "running".into(),
        1 if ln.secs < 0.95 => format!("done  {:.0} ms", ln.secs * 1000.0),
        1 => format!("done  {:.1} s", ln.secs),
        _ => "failed".into(),
    }
}

/// Labels and fills for the view the beam draws.
fn labels(p: &mut P, l: &Look, pal: &Pal, w: f32, h: f32) {
    let u = p.u;
    match (l.kind, l.data) {
        (Kind::Map, _) if stage(l).is_some() => {}
        (
            Kind::Show,
            Some(Data::Show {
                glyph,
                value,
                label,
                items,
            }),
        ) => {
            let lay = Show::of(l, w, h);
            // The figure beside the drawing (or alone in the middle), its caption under it.
            let align = if glyph.0.is_empty() { 0.5 } else { 0.0 };
            let (x, y) = lay.text;
            let up = if label.is_empty() { 0.0 } else { 12.0 * u };
            p.text(value, x, y - up, 56.0, pal.text, align);
            p.caps(
                label,
                x,
                y + if value.is_empty() { 0.0 } else { 34.0 * u },
                11.0,
                pal.signal,
                align,
            );
            for (i, it) in items.iter().enumerate() {
                let y = lay.bars.1 + i as f32 * lay.step;
                p.caps(
                    &it.0,
                    lay.bars.0 - 14.0 * u,
                    y - 4.0 * u,
                    10.0,
                    pal.text,
                    1.0,
                );
                let n = if it.1.fract() == 0.0 {
                    format!("{:.0}", it.1)
                } else {
                    format!("{:.1}", it.1)
                };
                p.text(
                    &n,
                    lay.bars.0 + lay.bars.2 + 14.0 * u,
                    y - 4.0 * u,
                    12.0,
                    pal.text,
                    0.0,
                );
            }
        }
        (Kind::Map, Some(Data::Map(mons, wins, target))) if !mons.is_empty() => {
            let at = fit(mons.iter().map(|m| (m.r.x, m.r.y, m.r.w, m.r.h)), w, h);
            for m in mons {
                let (x, y) = at(m.r.x, m.r.y);
                let (_, y2) = at(m.r.x, m.r.y + m.r.h);
                p.caps(
                    &format!(
                        "{}  ·  {}×{}  ·  WS {}",
                        m.name, m.r.w as i32, m.r.h as i32, m.ws
                    ),
                    x,
                    y2 + 16.0 * u,
                    9.0,
                    pal.dim,
                    0.0,
                );
                let _ = y;
                for win in wins.iter().filter(|x| x.ws == m.ws && &x.addr != target) {
                    let (x0, y0) = at(win.r.x, win.r.y);
                    let (x1, y1) = at(win.r.x + win.r.w, win.r.y + win.r.h);
                    p.c.solid(x0, y0, x1 - x0, y1 - y0, a(pal.accent, 0.10));
                    p.text(
                        &short(&win.class, 18),
                        x0 + 8.0 * u,
                        y0 + 14.0 * u,
                        10.0,
                        pal.dim,
                        0.0,
                    );
                }
            }
            if let Some(win) = wins.iter().find(|x| &x.addr == target) {
                p.caps(
                    &format!("{}  ·  WS {}", win.class, win.ws),
                    w / 2.0,
                    h * 0.2,
                    11.0,
                    pal.signal,
                    0.5,
                );
            }
            p.caps(
                "Live  ·  Hyprland",
                w / 2.0,
                h * 0.84,
                9.0,
                a(pal.dim, 0.8),
                0.5,
            );
        }
        (Kind::Level, Some(Data::Level(now, muted))) => {
            let (y0, amp) = (h * 0.52, h * 0.36);
            let from = match l.first {
                Some(Data::Level(v, _)) => *v,
                _ => *now,
            };
            let y1 = y0 - amp * from.min(1.5) * 0.62;
            let y2 = y0 - amp * now.min(1.5) * 0.62;
            if (from - now).abs() > 0.005 {
                p.dash(w * 0.06, y1, w * 0.82, a(pal.dim, 0.6));
                p.caps(
                    &format!("{:.0} %", from * 100.0),
                    w * 0.89,
                    y1,
                    10.0,
                    pal.dim,
                    0.0,
                );
            }
            p.dash(w * 0.06, y2, w * 0.82, pal.signal);
            p.caps(
                &format!(
                    "{:.0} %{}",
                    now * 100.0,
                    if *muted { "  muted" } else { "" }
                ),
                w * 0.89,
                y2,
                13.0,
                pal.signal,
                0.0,
            );
            let segs = 30;
            let on = (segs as f32 * now.min(1.0)).round() as usize;
            for i in 0..segs {
                let x = w * 0.3 + i as f32 * w * 0.4 / segs as f32;
                p.c.solid(
                    x,
                    h * 0.84,
                    w * 0.4 / segs as f32 - 3.0 * u,
                    8.0 * u,
                    if i < on {
                        pal.signal
                    } else {
                        a(pal.accent, 0.18)
                    },
                );
            }
            p.caps(
                &format!("{}  level", l.target),
                w * 0.3,
                h * 0.84 - 14.0 * u,
                9.0,
                pal.dim,
                0.0,
            );
        }
        (Kind::Media, Some(Data::Media(title, artist, playing))) => {
            p.text(&short(title, 40), w * 0.12, h * 0.2, 26.0, pal.text, 0.0);
            let st = if *playing { "playing" } else { "paused" };
            p.caps(
                &format!("{}  ·  {st}", short(artist, 30)),
                w * 0.12,
                h * 0.2 + 28.0 * u,
                10.0,
                pal.dim,
                0.0,
            );
        }
        (Kind::Radar, Some(Data::Radar(on, devs))) => {
            if devs.iter().any(|d| d.connected && same(&d.name, l.target)) {
                let y = h * 0.52;
                p.caps("This PC", w * 0.2 + 20.0 * u, y, 11.0, pal.text, 0.5);
                p.caps(
                    &short(l.target, 16),
                    w * 0.66 + 70.0 * u,
                    y,
                    11.0,
                    pal.text,
                    0.5,
                );
                p.caps("Connected", w * 0.43, y + 60.0 * u, 12.0, pal.signal, 0.5);
                return;
            }
            let (cx, cy, r) = (w * 0.5, h * 0.52, h * 0.3);
            // Blips between the rings (signal strength sets the distance, the order the
            // bearing), each named in a column on its side of the radar with a hairline leader.
            let at: Vec<(f32, f32)> = devs
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let dist = d.rssi.map_or(0.83, |v| match v {
                        -59.. => 0.17,
                        -74.. => 0.5,
                        _ => 0.83,
                    });
                    let ang = i as f32 * 2.4 + 0.6;
                    (cx + ang.cos() * r * dist, cy + ang.sin() * r * dist)
                })
                .collect();
            // Leaders first, so blips and the lock box sit on top of any that pass them.
            let rows: Vec<(f32, f32)> = at
                .iter()
                .map(|&(x, y)| {
                    // Each list runs top to bottom in the order of its blips, so leaders never cross.
                    let side = |q: &&(f32, f32)| (q.0 < cx) == (x < cx);
                    let slot = at
                        .iter()
                        .filter(side)
                        .filter(|q| q.1 < y || (q.1 == y && q.0 < x))
                        .count();
                    let n = at.iter().filter(side).count() as f32;
                    (
                        cx + (r + 48.0 * u) * if x < cx { -1.0 } else { 1.0 },
                        cy - r + (slot as f32 + 0.5) * 2.0 * r / n,
                    )
                })
                .collect();
            for (i, d) in devs.iter().enumerate() {
                let col = if same(&d.name, l.target) {
                    pal.signal
                } else {
                    pal.accent
                };
                let (lx, ly) = rows[i];
                let gap = if lx < cx { 6.0 } else { -6.0 } * u;
                p.c.line(at[i], (lx + gap, ly), 0.5 * u.max(1.0), a(col, 0.35));
            }
            for (i, d) in devs.iter().enumerate() {
                let (x, y) = at[i];
                let hit = same(&d.name, l.target);
                let col = if hit { pal.signal } else { pal.accent };
                // A point of light; the one asked for sits in a halo of glass.
                let dot = |c: &mut Canvas, r: f32, col: Rgba, rim: f32| {
                    round(c, (x - r, y - r, 2.0 * r, 2.0 * r), r, col, rim)
                };
                if hit {
                    dot(p.c, 13.0 * u, a(col, 0.22), u);
                }
                dot(p.c, 4.5 * u, col, 0.0);
                let (lx, ly) = rows[i];
                let align = if lx < cx { 1.0 } else { 0.0 };
                p.text(
                    &short(&d.name, 22),
                    lx,
                    ly - 7.0 * u,
                    11.0,
                    if hit { pal.text } else { pal.dim },
                    align,
                );
                let info = match (d.rssi, d.connected) {
                    (_, true) => "connected".to_string(),
                    (Some(v), _) => format!("{v} dBm"),
                    _ => "paired · away".into(),
                };
                let lock = if hit { "  ·  lock" } else { "" };
                p.caps(
                    &format!("{info}{lock}"),
                    lx,
                    ly + 8.0 * u,
                    8.5,
                    if hit { pal.signal } else { a(pal.dim, 0.8) },
                    align,
                );
            }
            // (The answer takes this place once it is spoken.)
            if l.phase != Phase::Speak {
                p.caps(
                    if *on { "Scanning" } else { "Bluetooth off" },
                    cx,
                    cy + r + 18.0 * u,
                    10.0,
                    pal.dim,
                    0.5,
                );
            }
        }
        (Kind::Procs, Some(Data::Procs(list))) => {
            for (i, (name, v)) in list.iter().enumerate() {
                let y = h * 0.30 + i as f32 * h * 0.13 + h * 0.02;
                let col = if i == 0 { pal.signal } else { pal.text };
                p.text(&short(name, 16), w * 0.12, y, 14.0, col, 0.0);
                p.caps(
                    &format!("{:.0} %", v * 100.0),
                    w * 0.3,
                    y,
                    13.0,
                    if i == 0 { pal.signal } else { pal.dim },
                    1.0,
                );
                p.c.solid(
                    w * 0.36,
                    y + h * 0.03,
                    w * 0.44,
                    u.max(1.0),
                    a(pal.dim, 0.25),
                );
                let on = (12.0 * v / 0.5).round() as usize;
                for k in 0..12 {
                    p.c.solid(
                        w * 0.8 + 20.0 * u + k as f32 * 7.0 * u,
                        y - 4.0 * u,
                        5.0 * u,
                        8.0 * u,
                        if k < on {
                            if i == 0 { pal.signal } else { pal.accent }
                        } else {
                            a(pal.accent, 0.15)
                        },
                    );
                }
            }
        }
        _ if !l.lanes.is_empty() => {
            let (x0, x1) = (w * 0.33, w * 0.94);
            p.caps("Plan", x0, h * 0.24, 9.0, pal.dim, 0.0);
            let skip = l.lanes.len().saturating_sub(5);
            for (i, ln) in l.lanes.iter().skip(skip).enumerate() {
                let y = h * 0.30 + i as f32 * h * 0.12;
                let col = match ln.state {
                    0 => pal.signal,
                    1 => pal.accent,
                    _ => pal.red,
                };
                p.caps(
                    &format!("CH{}", i + skip + 3),
                    x0,
                    y - 8.0 * u,
                    9.0,
                    col,
                    0.0,
                );
                p.text(
                    &short(&ln.label, 60),
                    x0 + 46.0 * u,
                    y - 8.0 * u,
                    12.0,
                    pal.text,
                    0.0,
                );
                p.caps(&state(ln), x1, y - 8.0 * u, 9.0, col, 1.0);
            }
        }
        _ => {}
    }
}

/// Lines of at most `max` px, the last ones kept (three at most).
fn wrap(f: &FontVec, size: f32, t: &str, max: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in t.split_whitespace() {
        match out.last_mut() {
            Some(l) if text_width(f, size, &format!("{l} {word}")) <= max => {
                l.push(' ');
                l.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    let n = out.len();
    out.split_off(n.saturating_sub(3))
}
