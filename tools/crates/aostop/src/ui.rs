//! Layout, painting and hit testing, in logical pixels (times `scale` when
//! drawn). The view fills its tile. Overview: one graph per resource (CPU,
//! memory, GPU), each its last minute as LED columns, laid out in a grid that
//! follows the tile's shape. Click one and it opens: its graph on top, then the
//! processes from most to least of that resource. CPU, memory and GPU each
//! carry a second series in the theme's yellow: what AI agents (and every
//! process they started) use, with its own number beside the total.

use ab_glyph::FontVec;

use crate::draw::{Canvas, Rgba, text_width};
use crate::gpu::Gpu;
use crate::plot::Plot;
use crate::sys::{HIST, Hist, Proc, Sys};
use crate::theme::Theme;

const PAD: f32 = 24.0;
const GAP: f32 = 12.0;
/// The opened resource's graph, above its processes.
const STRIP: f32 = 196.0;
pub const ROW: f32 = 36.0;
/// Width of the column holding a row's kill button.
const END: f32 = 112.0;

/// A resource: a graph in the overview, a process list when opened.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Cpu,
    Mem,
    Gpu,
}

impl Kind {
    /// This process's share of the resource (0..1).
    pub fn share(self, p: &Proc, v: &View) -> f32 {
        match self {
            Kind::Cpu => p.cpu,
            Kind::Mem => p.mem as f32 / v.sys.mem.1.max(1) as f32,
            Kind::Gpu => p.gpu as f32 / v.gpu.map_or(1, |g| g.0.vram.1.max(1)) as f32,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Open(Kind),
    Back,
    /// A process row, by pid.
    Row(i32),
    End(i32),
}

pub type Rect = (f32, f32, f32, f32);

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .rev()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

pub struct View<'a> {
    pub sys: &'a Sys,
    /// The GPU, its use over the last minute and the agents' part of it.
    pub gpu: Option<(&'a Gpu, &'a Hist, &'a Hist)>,
    /// Total power over the last minute, as a share of the highest seen.
    pub power: &'a Hist,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    pub w: f32,
    pub h: f32,
    pub hover: Option<Hit>,
    /// The opened resource, or the overview.
    pub open: Option<Kind>,
    /// Indices into `sys.procs`, most of `open` first.
    pub order: &'a [usize],
    pub scroll: usize,
    pub sel: Option<i32>,
    /// Where the selection's glass is now (its spring), in rows from the first shown.
    pub sel_at: f32,
    /// A process sent SIGTERM that has not exited yet: its button forces it.
    pub ending: Option<i32>,
    pub status: &'a str,
}

/// The selection's glass, rendered once per size and theme and then copied to
/// whichever row it sits on: a full-width lens is the costliest thing drawn.
#[derive(Default)]
pub struct Cache {
    key: (usize, usize, u32, u32),
    strip: Vec<u8>,
}

/// What `paint` laid out: the hit regions, how many rows fit, and the row the
/// selection's glass wants to be on.
pub struct Layout {
    pub hits: Vec<(Rect, Hit)>,
    pub rows: usize,
    pub sel: Option<f32>,
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
}

impl P<'_, '_> {
    fn rect(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let s = self.v.scale;
        self.c.fill(x * s, y * s, x * s + w * s, y * s + h * s, col);
    }
    fn text(&mut self, x: f32, cy: f32, size: f32, s: &str, col: u32) {
        let k = self.v.scale;
        self.c
            .text(self.v.font, size * k, x * k, cy * k, s, Rgba::hex(col, 1.0));
    }
    /// Right-aligned at `right`.
    fn rtext(&mut self, right: f32, cy: f32, size: f32, s: &str, col: u32) {
        let w = text_width(self.v.font, size, s);
        self.text(right - w, cy, size, s, col);
    }
    fn fit(&self, size: f32, s: &str, max: f32) -> String {
        let f = |s: &str| text_width(self.v.font, size, s);
        if f(s) <= max {
            return s.into();
        }
        let mut out: String = s.into();
        while out.pop().is_some() && f(&(out.clone() + "…")) > max {}
        out + "…"
    }
    /// The liquid-glass kit's Button, square; the accent rises deep to bright.
    fn glass(&mut self, r: Rect, hover: bool, tint: (u32, f32)) {
        let t = self.v.t;
        let mut l = aosglass::button(r, hover as u8 as f32, 0.0, tint);
        if tint.0 == t.accent {
            (l.tint.0, l.tint_to) = (t.deep, t.accent);
        }
        let (w, h) = (self.c.w, self.c.h);
        aosglass::lens(self.c.buf, w, h, self.v.scale, &l, t.bg);
    }
    /// The accent LED cells over `r` (logical px): `vals` as columns.
    fn cells(&mut self, r: Rect, vals: &[f32], cell: f32) {
        let t = self.v.t;
        let ab = (Rgba::hex(t.deep, 0.95), Rgba::hex(t.accent, 1.0));
        self.cells_in(r, vals, cell, ab, Rgba::hex(t.text, 0.05));
    }
    fn cells_in(
        &mut self,
        (x, y, w, h): Rect,
        vals: &[f32],
        cell: f32,
        ab: (Rgba, Rgba),
        off: Rgba,
    ) {
        let s = self.v.scale;
        self.c.cells(
            (x * s, y * s, w * s, h * s),
            vals,
            (cell * s).round(),
            s,
            ab,
            off,
        );
    }
    /// One resource's graph over `r`: a quiet pane, its name, a big value, two
    /// lines, and its last minute as LED columns filling the rest. `side`
    /// puts the graph beside the text (the opened strip) instead of below.
    fn graph(&mut self, r: Rect, g: &Graph, hover: bool, side: bool) {
        let t = self.v.t;
        self.rect(r, Rgba::hex(t.text, if hover { 0.06 } else { 0.035 }));
        let (x, y) = (r.0 + 20.0, r.1);
        self.text(x, y + 30.0, 20.0, g.name, t.accent);
        self.text(x, y + 74.0, 42.0, &g.big, t.text);
        // The agents' part: its own number, in their colour, beside the total.
        let agent = (
            Rgba::hex(aosglass::mix(t.yellow, 0, 0.3), 1.0),
            Rgba::hex(t.yellow, 1.0),
        );
        let mut taken = x;
        if let Some(a) = &g.agent {
            let bx = x + text_width(self.v.font, 42.0, &g.big) + 18.0;
            let label = format!("agents {}", a.1);
            self.text(bx, y + 80.0, 18.0, &label, t.yellow);
            taken = bx + text_width(self.v.font, 18.0, &label);
        }
        self.text(x, y + 116.0, 20.0, &g.lines[0], t.fg);
        self.text(x, y + 146.0, 20.0, &g.lines[1], t.dim);
        // Newest on the right; the minute fills in from there.
        let minute = |h: &Hist| {
            let mut vals = vec![0.0; HIST];
            let h: Vec<f32> = h.iter().collect();
            vals[HIST - h.len()..].copy_from_slice(&h);
            vals
        };
        let vals = minute(g.hist);
        let avals = g.agent.as_ref().map(|a| minute(a.2));
        let a = if side {
            let x0 = r.0 + (r.2 * 0.35).max(300.0);
            (x0, r.1 + 20.0, r.0 + r.2 - 20.0 - x0, r.3 - 40.0)
        } else {
            let top = r.1 + 172.0;
            (
                r.0 + 20.0,
                top,
                r.2 - 40.0,
                (r.1 + r.3 - 20.0 - top).max(0.0),
            )
        };
        if a.2 > 40.0 && a.3 > 12.0 {
            let (t, s) = (self.v.t, self.v.scale);
            let ab = (Rgba::hex(t.deep, 0.95), Rgba::hex(t.accent, 1.0));
            let px = (a.0 * s, a.1 * s, a.2 * s, a.3 * s);
            match g.style {
                // LED columns, btop's: cells grow with the graph.
                // The agents' cells, from the floor, lit over the total's.
                Style::Cells => {
                    let cell = (a.3 / 18.0).clamp(3.0, 12.0).floor();
                    self.cells(a, &vals, cell);
                    if let Some(av) = &avals {
                        self.cells_in(a, av, cell, agent, Rgba(0.0, 0.0, 0.0, 0.0));
                    }
                }
                // A waffle of 100 squares, one per percent, filled in reading order.
                Style::Waffle => {
                    let (cols, rows) = (20.0, 5.0);
                    let gap = 3.0;
                    // Across the whole width; square until the height runs out.
                    let cw = (a.2 + gap) / cols - gap;
                    let c = cw.min((a.3 + gap) / rows - gap);
                    let lit = (g.now * 100.0).round() as usize;
                    // The agents' squares come first, in their colour.
                    let alit = g
                        .agent
                        .as_ref()
                        .map_or(0, |a| (a.0 * 100.0).round() as usize);
                    for i in 0..100 {
                        let (cx, cy) = ((i % 20) as f32, (i / 20) as f32);
                        let (x, y) = (
                            a.0 + cx * (cw + gap),
                            a.1 + a.3 - (rows - cy) * (c + gap) + gap,
                        );
                        // Each part runs its own gradient, first square to last.
                        let (ab, k) = if i < alit {
                            (agent, i as f32 / alit.max(2) as f32)
                        } else {
                            (ab, i as f32 / 99.0)
                        };
                        let m = |p: f32, q: f32| p + (q - p) * k;
                        let col = if i < lit.max(alit) {
                            Rgba(m(ab.0.0, ab.1.0), m(ab.0.1, ab.1.1), m(ab.0.2, ab.1.2), 1.0)
                        } else {
                            Rgba::hex(t.text, 0.05)
                        };
                        self.c.fill(x * s, y * s, (x + cw) * s, (y + c) * s, col);
                    }
                }
                // A smooth area under a bright line.
                Style::Area => {
                    let ab = (Rgba::hex(t.deep, 0.05), Rgba::hex(t.accent, 0.5));
                    self.c.area(px, &vals, ab, Rgba::hex(t.accent, 0.95));
                    if let Some(av) = &avals {
                        let ab = (Rgba::hex(t.yellow, 0.0), Rgba::hex(t.yellow, 0.45));
                        self.c.area(px, av, ab, Rgba::hex(t.yellow, 0.95));
                    }
                }
                // Thin bars, close together: a spectrum of the last minute.
                Style::Bars => self.c.bars(px, &vals, (2.0 * s).round(), ab),
            }
        }
        // CPU: one LED column per thread, top right.
        if let Some(cores) = g.cores {
            let n = cores.len().max(1) as f32;
            let right = if side { a.0 - 24.0 } else { r.0 + r.2 - 20.0 };
            // Narrower columns rather than over the agents' number.
            let bw = ((r.2 * 0.3) / n)
                .clamp(3.0, 12.0)
                .min((right - taken - 24.0) / n);
            self.cells((right - n * bw, r.1 + 20.0, n * bw - 1.0, 64.0), cores, 3.0);
        }
    }
}

/// Each resource draws its own kind of graph.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Cells,
    Waffle,
    Area,
    Bars,
}

/// What a resource's graph shows.
struct Graph<'a> {
    /// The process list it opens, if any (power has none: no per-process meter).
    res: Option<Kind>,
    style: Style,
    /// The value now (0..1), for graphs that show only the present.
    now: f32,
    name: &'static str,
    big: String,
    lines: [String; 2],
    hist: &'a Hist,
    cores: Option<&'a [f32]>,
    /// The agents' part: now (0..1), as text, and over the last minute.
    agent: Option<(f32, String, &'a Hist)>,
}

fn graphs<'a>(v: &View<'a>) -> Vec<Graph<'a>> {
    let sys = v.sys;
    let temp = |c: Option<f32>| c.map_or(String::new(), |c| format!(" · {c:.0}°C"));
    let pct = |x: f32| format!("{:.0}%", x * 100.0);
    let (used, total) = sys.mem;
    let mut out = vec![
        Graph {
            res: Some(Kind::Cpu),
            style: Style::Cells,
            now: sys.cpu,
            name: "cpu",
            big: pct(sys.cpu),
            lines: [
                format!("{} threads{}", sys.cores.len(), temp(sys.temp)),
                format!("load {:.2}", sys.load)
                    + &sys
                        .boot
                        .map_or(String::new(), |b| format!(" · booted in {b:.1}s")),
            ],
            hist: &sys.cpu_hist,
            cores: Some(&sys.cores),
            agent: Some((sys.agent.0, pct(sys.agent.0), &sys.agent_cpu)),
        },
        Graph {
            res: Some(Kind::Mem),
            style: Style::Waffle,
            now: used as f32 / total.max(1) as f32,
            name: "mem",
            big: pct(used as f32 / total.max(1) as f32),
            lines: [
                format!("{} of {}", bytes(used), bytes(total)),
                if sys.swap.1 > 0 {
                    format!("swap {} of {}", bytes(sys.swap.0), bytes(sys.swap.1))
                } else {
                    String::new()
                },
            ],
            hist: &sys.mem_hist,
            cores: None,
            agent: Some((
                sys.agent.1 as f32 / total.max(1) as f32,
                bytes(sys.agent.1),
                &sys.agent_mem,
            )),
        },
    ];
    if let Some((g, hist, ahist)) = v.gpu {
        let mut l1 = g.name.clone() + &temp(g.temp);
        if let Some(w) = g.watts {
            l1 += &format!(" · {w:.0} W");
        }
        out.push(Graph {
            res: Some(Kind::Gpu),
            style: Style::Area,
            now: g.util,
            name: "gpu",
            big: pct(g.util),
            lines: [
                l1,
                format!("vram {} of {}", bytes(g.vram.0), bytes(g.vram.1)),
            ],
            hist,
            cores: None,
            agent: Some((g.agent, pct(g.agent), ahist)),
        });
    }
    // Power: every sensor summed, RAPL (platform, else packages + DRAM) plus
    // graphics. Board, drives and fans have none, so this is close to, not, the wall.
    let gw = v.gpu.and_then(|g| g.0.watts);
    if sys.watts.is_some() || gw.is_some() {
        let part =
            |n: &str, w: Option<f32>| w.map_or(format!("{n} n/a"), |w| format!("{n} {w:.0} W"));
        out.push(Graph {
            res: None,
            style: Style::Bars,
            now: 0.0,
            name: "power",
            big: format!("{:.0} W", sys.watts.unwrap_or(0.0) + gw.unwrap_or(0.0)),
            lines: [
                format!("{} · {}", part("cpu", sys.watts), part("gpu", gw)),
                if sys.watts.is_some() {
                    let mut n: Vec<&str> = sys.rapl.iter().map(|z| z.name.as_str()).collect();
                    n.extend(gw.map(|_| "gpu"));
                    format!("sum of {}", n.join(" + "))
                } else {
                    "cpu: RAPL root-only (70-rapl.rules)".into()
                },
            ],
            hist: v.power,
            cores: None,
            agent: None,
        });
    }
    out
}

/// Paint the view into `c` (physical pixels).
pub fn paint(c: &mut Canvas, v: &View, cache: &mut Cache) -> Layout {
    let (t, sys) = (v.t, v.sys);
    let mut p = P { c, v };
    // Nearly opaque: the compositor's blur is light, and small text must not
    // compete with what is behind.
    let (w, h) = (p.c.w, p.c.h);
    p.c.glass(0, 0, w, h, Rgba::hex(t.bg, 0.97), 10.0 * v.scale);
    let mut hits = Vec::new();
    let (x0, right) = (PAD, v.w - PAD);
    let gs = graphs(v);

    let Some(open) = v.open else {
        // Overview: a grid of graphs shaped like the tile (a row when wide,
        // a column when tall), filling it.
        let (w, h) = (right - x0, v.h - 2.0 * PAD);
        let n = gs.len();
        // The column count whose graphs come closest to a 16:9 card, full
        // rows preferred.
        let fit = |c: usize| {
            let r = n.div_ceil(c) as f32;
            ((w / c as f32) / (h / r) / 1.8).ln().abs()
                + if n.is_multiple_of(c) { 0.0 } else { 0.35 }
        };
        let cols = (1..=n)
            .min_by(|&a, &b| fit(a).total_cmp(&fit(b)))
            .unwrap_or(1);
        let rows = n.div_ceil(cols);
        let ch = (h - GAP * (rows - 1) as f32) / rows as f32;
        for (i, g) in gs.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            // The last row's graphs share its whole width.
            let k = if row == rows - 1 {
                n - row * cols
            } else {
                cols
            };
            let cw = (w - GAP * (k - 1) as f32) / k as f32;
            let r = (
                x0 + col as f32 * (cw + GAP),
                PAD + row as f32 * (ch + GAP),
                cw,
                ch,
            );
            let hit = g.res.map(Hit::Open);
            p.graph(r, g, hit.is_some() && v.hover == hit, false);
            if let Some(h) = hit {
                hits.push((r, h));
            }
        }
        return Layout {
            hits,
            rows: 0,
            sel: None,
        };
    };

    // Opened: its graph across the top (click it or Esc to go back), then the
    // processes, most first.
    let g = gs.iter().find(|g| g.res == Some(open)).unwrap_or(&gs[0]);
    let r = (x0, PAD, right - x0, STRIP);
    p.graph(r, g, v.hover == Some(Hit::Back), true);
    hits.push((r, Hit::Back));
    let info = if v.status.is_empty() {
        let up = sys.uptime;
        format!(
            "{} tasks · up {}h {:02}m · esc: back",
            sys.procs.len(),
            up / 3600,
            up / 60 % 60
        )
    } else {
        v.status.into()
    };
    let col = if v.status.is_empty() { t.dim } else { t.yellow };
    p.text(x0 + 20.0, PAD + 176.0, 16.0, &info, col);
    let y = PAD + STRIP + GAP + 14.0;
    let c_val = right - END;
    let c_meter = c_val - 100.0 - 110.0;
    let c_pid = c_meter - 40.0;
    p.text(x0 + 12.0, y, 13.0, "name", t.dim);
    p.rtext(c_pid, y, 13.0, "pid", t.dim);
    let unit = match open {
        Kind::Cpu => "cpu%",
        Kind::Mem => "mem",
        Kind::Gpu => "vram",
    };
    p.rtext(c_val, y, 13.0, unit, t.accent);

    let y = y + 22.0;
    let rows = (((v.h - PAD - y) / ROW).floor().max(0.0)) as usize;
    let shown = &v.order[v.scroll.min(v.order.len())..];
    let shown = &shown[..rows.min(shown.len())];
    let sel = v
        .sel
        .and_then(|s| shown.iter().position(|&i| sys.procs[i].pid == s))
        .map(|i| i as f32);
    // The selection's glass gliding between rows (from the cache), hover over it.
    if let Some(sr) = sel {
        let at = if v.sel_at.is_nan() { sr } else { v.sel_at };
        let s = v.scale;
        let (w, sh) = (p.c.w, (1.5 * ROW * s).round() as usize);
        let top = ((y + (at - 0.25) * ROW) * s).round() as isize;
        let key = (w, sh, t.accent, t.bg);
        if cache.key != key {
            // Under the glass sits only the panel's glass: take it from here.
            let from = top.clamp(0, p.c.h.saturating_sub(sh) as isize) as usize * w * 4;
            let mut strip = p.c.buf[from..from + w * sh * 4].to_vec();
            let mut l =
                aosglass::button((x0, ROW / 4.0, right - x0, ROW), 0.0, 0.0, (t.accent, 0.22));
            (l.tint.0, l.tint_to) = (t.deep, t.accent);
            aosglass::lens(&mut strip, w, sh, s, &l, t.bg);
            *cache = Cache { key, strip };
        }
        for (r, row) in cache.strip.chunks_exact(w * 4).enumerate() {
            let ty = top + r as isize;
            if (0..p.c.h as isize).contains(&ty) {
                let i = ty as usize * w * 4;
                p.c.buf[i..i + w * 4].copy_from_slice(row);
            }
        }
    }
    for (k, &i) in shown.iter().enumerate() {
        let pid = sys.procs[i].pid;
        if matches!(v.hover, Some(Hit::Row(p) | Hit::End(p)) if p == pid) {
            p.rect(
                (x0, y + k as f32 * ROW, right - x0, ROW),
                Rgba::hex(t.text, aosglass::HOVER * 0.6),
            );
        }
    }
    for (k, &i) in shown.iter().enumerate() {
        let pr = &sys.procs[i];
        let (ry, cy) = (y + k as f32 * ROW, y + k as f32 * ROW + ROW / 2.0);
        let on = Some(k as f32) == sel;
        let name = p.fit(15.0, &pr.name, c_pid - 60.0 - x0 - 12.0);
        // An agent's process: its name in the agents' colour.
        let nc = if pr.agent { t.yellow } else { t.text };
        p.text(x0 + 12.0, cy, 15.0, &name, nc);
        p.rtext(c_pid, cy, 13.0, &pr.pid.to_string(), t.dim);
        // htop's meter: ten cells of this process's share, then the amount.
        let share = open.share(pr, v);
        let lit = if share > 0.0005 {
            (share * 10.0).ceil().min(10.0) as usize
        } else {
            0
        };
        let m: Vec<f32> = (0..10).map(|i| (i < lit) as u8 as f32).collect();
        p.cells((c_meter, cy - 5.0, 100.0, 10.0), &m, 10.0);
        let val = match open {
            Kind::Cpu => format!("{:.1}%", pr.cpu * 100.0),
            Kind::Mem => bytes(pr.mem),
            Kind::Gpu => bytes(pr.gpu),
        };
        p.rtext(c_val, cy, 14.0, &val, if lit > 0 { t.text } else { t.dim });
        hits.push(((x0, ry, right - x0, ROW), Hit::Row(pr.pid)));
        // End: on the hovered or selected row only. A quiet red label that
        // swells into glass under the pointer.
        let hov = matches!(v.hover, Some(Hit::Row(p) | Hit::End(p)) if p == pr.pid);
        if hov || on {
            let label = if v.ending == Some(pr.pid) {
                "kill -9"
            } else {
                "kill"
            };
            let w = text_width(v.font, 13.0, label) + 20.0;
            let r = (right - w - 4.0, ry + 4.0, w, ROW - 8.0);
            let over = v.hover == Some(Hit::End(pr.pid));
            if over {
                p.glass(r, true, (t.red, 0.85));
            }
            p.text(
                r.0 + 10.0,
                cy,
                13.0,
                label,
                if over { 0xffffff } else { t.red },
            );
            hits.push((r, Hit::End(pr.pid)));
        }
    }
    Layout { hits, rows, sel }
}

pub fn bytes(b: u64) -> String {
    let g = b as f64 / (1u64 << 30) as f64;
    if g >= 1.0 {
        format!("{g:.1} GB")
    } else {
        format!("{} MB", b >> 20)
    }
}
