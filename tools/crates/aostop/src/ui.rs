//! Layout, painting and hit testing, in logical pixels (times `scale` when
//! drawn). The view fills its tile: three cards (CPU, memory, GPU) with their
//! last minute as LED columns, then the processes, as many rows as fit.

use ab_glyph::FontVec;

use crate::draw::{Canvas, Rgba, text_width};
use crate::gpu::Gpu;
use crate::sys::{HIST, Hist, Sys};
use crate::theme::Theme;

const PAD: f32 = 24.0;
const GAP: f32 = 12.0;
const CARD: f32 = 232.0;
const GRAPH: f32 = 72.0;
pub const ROW: f32 = 36.0;
const HEAD: f32 = 34.0;
/// Width of the column holding a row's End button.
const END: f32 = 112.0;

/// What the processes are sorted by.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Col {
    Name,
    Cpu,
    Mem,
    Gpu,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Sort(Col),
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
    pub gpu: Option<(&'a Gpu, &'a Hist)>,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    pub w: f32,
    pub h: f32,
    pub hover: Option<Hit>,
    pub sort: Col,
    /// Indices into `sys.procs`, sorted.
    pub order: &'a [usize],
    pub scroll: usize,
    pub sel: Option<i32>,
    /// Where the glass markers are now (their springs): the selection's row
    /// (in rows from the first shown) and the sort marker's x and width.
    pub sel_at: f32,
    pub sort_at: (f32, f32),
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

/// What `paint` laid out: the hit regions, how many rows fit, and where the
/// markers want to be (the selection's row, the sort header's x and width).
pub struct Layout {
    pub hits: Vec<(Rect, Hit)>,
    pub rows: usize,
    pub sel: Option<f32>,
    pub sort: (f32, f32),
}

pub fn bytes(b: u64) -> String {
    let g = b as f64 / (1u64 << 30) as f64;
    if g >= 1.0 {
        format!("{g:.1} GB")
    } else {
        format!("{} MB", b >> 20)
    }
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
}

impl P<'_, '_> {
    fn rect(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let s = self.v.scale;
        self.c.rect(x * s, y * s, w * s, h * s, col);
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
    fn cells(&mut self, (x, y, w, h): Rect, vals: &[f32], cell: f32) {
        let (t, s) = (self.v.t, self.v.scale);
        let ab = (Rgba::hex(t.deep, 0.95), Rgba::hex(t.accent, 1.0));
        let off = Rgba::hex(t.text, 0.05);
        self.c.cells(
            (x * s, y * s, w * s, h * s),
            vals,
            (cell * s).round(),
            s,
            ab,
            off,
        );
    }
    /// A card: a quiet pane, its title, a big value, two lines and its last
    /// minute as LED columns along the bottom (btop's graphs, in glass).
    fn card(&mut self, r: Rect, title: &str, big: &str, lines: [&str; 2], hist: &Hist) {
        let t = self.v.t;
        self.rect(r, Rgba::hex(t.text, 0.035));
        let (x, y) = (r.0 + 18.0, r.1);
        self.text(x, y + 24.0, 13.0, title, t.accent);
        self.text(x, y + 62.0, 34.0, big, t.text);
        self.text(x, y + 98.0, 13.0, lines[0], t.fg);
        self.text(x, y + 118.0, 13.0, lines[1], t.dim);
        // Newest on the right; the minute fills in from there.
        let mut vals = vec![0.0; HIST];
        let h: Vec<f32> = hist.iter().collect();
        vals[HIST - h.len()..].copy_from_slice(&h);
        self.cells(
            (r.0 + 18.0, r.1 + r.3 - GRAPH - 14.0, r.2 - 36.0, GRAPH),
            &vals,
            4.0,
        );
    }
}

/// Paint the view into `c` (physical pixels).
pub fn paint(c: &mut Canvas, v: &View, cache: &mut Cache) -> Layout {
    let (t, sys) = (v.t, v.sys);
    let mut p = P { c, v };
    // Denser than the cards so small text stays clear of what is behind.
    p.c.glass(Rgba::hex(t.bg, 0.97), 10.0 * v.scale);
    let mut hits = Vec::new();
    let (x0, right) = (PAD, v.w - PAD);

    // Header: the name, and how many processes and how long since boot.
    let hy = PAD + 12.0;
    p.text(x0, hy, 18.0, "performance", t.text);
    let up = sys.uptime;
    let info = if v.status.is_empty() {
        format!(
            "{} tasks · up {}h {:02}m",
            sys.procs.len(),
            up / 3600,
            up / 60 % 60
        )
    } else {
        v.status.into()
    };
    let col = if v.status.is_empty() { t.dim } else { t.yellow };
    p.rtext(right, hy, 13.0, &info, col);

    // Cards.
    let y = PAD + 40.0;
    let n = 2.0 + v.gpu.is_some() as u8 as f32;
    let cw = (right - x0 - GAP * (n - 1.0)) / n;
    let card = |i: f32| (x0 + i * (cw + GAP), y, cw, CARD);
    let temp = |c: Option<f32>| c.map_or(String::new(), |c| format!(" · {c:.0}°C"));
    let r = card(0.0);
    p.card(
        r,
        "cpu",
        &format!("{:.0}%", sys.cpu * 100.0),
        [
            &format!("{} threads{}", sys.cores.len(), temp(sys.temp)),
            &format!("load {:.2}", sys.load),
        ],
        &sys.cpu_hist,
    );
    // One LED column per thread, top right of the CPU card.
    let n = sys.cores.len().max(1) as f32;
    let bw = ((r.2 * 0.45) / n).clamp(3.0, 10.0);
    p.cells(
        (r.0 + r.2 - 18.0 - n * bw, r.1 + 18.0, n * bw - 1.0, 58.0),
        &sys.cores,
        3.0,
    );
    let (used, total) = sys.mem;
    let swap = if sys.swap.1 > 0 {
        format!("swap {} of {}", bytes(sys.swap.0), bytes(sys.swap.1))
    } else {
        String::new()
    };
    p.card(
        card(1.0),
        "mem",
        &format!("{:.0}%", used as f32 * 100.0 / total.max(1) as f32),
        [&format!("{} of {}", bytes(used), bytes(total)), &swap],
        &sys.mem_hist,
    );
    if let Some((g, hist)) = v.gpu {
        let mut l1 = g.name.clone();
        l1 += &temp(g.temp);
        if let Some(w) = g.watts {
            l1 += &format!(" · {w:.0} W");
        }
        let l2 = format!("vram {} of {}", bytes(g.vram.0), bytes(g.vram.1));
        p.card(
            card(2.0),
            "gpu",
            &format!("{:.0}%", g.util * 100.0),
            [&l1, &l2],
            hist,
        );
    }

    // Processes: header, then rows. Columns right to left.
    let gpu_col = v.gpu.is_some_and(|g| !g.0.procs.is_empty());
    let c_end = right;
    let c_gpu = c_end - END;
    let c_mem = c_gpu - if gpu_col { 120.0 } else { 0.0 };
    let c_cpu = c_mem - 116.0;
    let c_pid = c_cpu - 150.0;
    let y = y + CARD + 2.0 * GAP;
    let heads = [
        (Col::Name, "name", x0 + 12.0, false),
        (Col::Cpu, "cpu%", c_cpu, true),
        (Col::Mem, "mem", c_mem, true),
        (Col::Gpu, "vram", c_gpu, true),
    ];
    let mut sort = (0.0, 0.0);
    for &(col, label, at, rt) in &heads[..3 + gpu_col as usize] {
        let w = text_width(v.font, 13.0, label) + 20.0;
        let r = (
            if rt { at - w + 10.0 } else { at - 10.0 },
            y + 2.0,
            w,
            HEAD - 4.0,
        );
        if col == v.sort {
            sort = (r.0, r.2);
        }
        hits.push((r, Hit::Sort(col)));
    }
    // The sort marker: a glass slab that glides between the headers.
    let (sx, sw) = if v.sort_at.1 > 0.0 { v.sort_at } else { sort };
    p.glass((sx, y + 2.0, sw, HEAD - 4.0), false, (t.accent, 0.5));
    for &(col, label, at, rt) in &heads[..3 + gpu_col as usize] {
        let fg = if col == v.sort {
            0xffffff
        } else if v.hover == Some(Hit::Sort(col)) {
            t.text
        } else {
            t.dim
        };
        if rt {
            p.rtext(at, y + HEAD / 2.0, 13.0, label, fg);
        } else {
            p.text(at, y + HEAD / 2.0, 13.0, label, fg);
        }
    }
    p.rtext(c_pid, y + HEAD / 2.0, 13.0, "pid", t.dim);

    let y = y + HEAD + 4.0;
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
        p.text(x0 + 12.0, cy, 15.0, &name, t.text);
        p.rtext(c_pid, cy, 13.0, &pr.pid.to_string(), t.dim);
        let cpu = pr.cpu * 100.0;
        let ccol = if cpu >= 0.05 { t.text } else { t.dim };
        p.rtext(c_cpu, cy, 14.0, &format!("{cpu:.1}%"), ccol);
        // htop's meter: ten cells, one per 10% of the whole CPU.
        let lit = (pr.cpu * 10.0).ceil().min(10.0) as usize;
        let m: Vec<f32> = (0..10).map(|i| (i < lit) as u8 as f32).collect();
        p.cells((c_cpu - 128.0, cy - 5.0, 60.0, 10.0), &m, 10.0);
        p.rtext(c_mem, cy, 14.0, &bytes(pr.mem), t.fg);
        if gpu_col && pr.gpu > 0 {
            p.rtext(c_gpu, cy, 14.0, &bytes(pr.gpu), t.fg);
        }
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
            let r = (c_end - w - 4.0, ry + 4.0, w, ROW - 8.0);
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
    Layout {
        hits,
        rows,
        sel,
        sort,
    }
}
