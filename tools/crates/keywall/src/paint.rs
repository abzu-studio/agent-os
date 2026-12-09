//! Lays out the keybind groups over a dark gradient. Everything is sized
//! from the output height (unit `u` = height / 1440), so it scales to any
//! resolution; columns wrap to two rows when the screen is too narrow.

use ab_glyph::FontVec;

use crate::binds::Group;
use crate::draw::{Canvas, Rgba, text_width};

pub struct Fonts {
    pub sans: FontVec,
    pub mono: FontVec,
}

const TEXT: Rgba = Rgba::hex(0xe6edf3, 0.92);
const DIM: Rgba = Rgba::hex(0x8b98a5, 1.0);
const MOD_TEXT: Rgba = Rgba::hex(0x9fb3c8, 0.9);
const CHIP_EDGE: Rgba = Rgba::hex(0xffffff, 0.10);
const CHIP_FILL: Rgba = Rgba::hex(0x121a23, 1.0);
const KEY_FILL: Rgba = Rgba::hex(0x17222e, 1.0);
// The two colours of the active window border in hyprland.lua.
const CYAN: (f32, f32, f32) = (0x33 as f32 / 255.0, 0xcc as f32 / 255.0, 1.0);
const GREEN: (f32, f32, f32) = (0.0, 1.0, 0x99 as f32 / 255.0);

fn accent(t: f32, a: f32) -> Rgba {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba(l(CYAN.0, GREEN.0), l(CYAN.1, GREEN.1), l(CYAN.2, GREEN.2), a)
}

/// Opaque background: vertical gradient, two faint glows in the border
/// colours, and a sparse dot grid. Dithered to avoid banding.
fn background(c: &mut Canvas, u: f32) {
    let (w, h) = (c.w as f32, c.h as f32);
    let top = (0x0c as f32, 0x11 as f32, 0x17 as f32);
    let bot = (0x05 as f32, 0x07 as f32, 0x0a as f32);
    let glows = [
        (w * 0.12, h * 0.10, h * 0.95, CYAN, 0.085),
        (w * 0.90, h * 0.95, h * 0.85, GREEN, 0.055),
    ];
    let grid = (48.0 * u).max(8.0);
    let dot = 1.1 * u;
    for y in 0..c.h {
        let fy = y as f32 + 0.5;
        let t = fy / h;
        let base = [
            top.0 + (bot.0 - top.0) * t,
            top.1 + (bot.1 - top.1) * t,
            top.2 + (bot.2 - top.2) * t,
        ];
        let gy = (fy % grid - grid / 2.0).abs();
        let row = &mut c.buf[y * c.w * 4..(y + 1) * c.w * 4];
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let fx = x as f32 + 0.5;
            let mut rgb = base;
            for &(gx, gy0, r, col, a) in &glows {
                let d = ((fx - gx).powi(2) + (fy - gy0).powi(2)).sqrt() / r;
                if d < 1.0 {
                    let k = (1.0 - d) * (1.0 - d) * a * 255.0;
                    rgb[0] += col.0 * k;
                    rgb[1] += col.1 * k;
                    rgb[2] += col.2 * k;
                }
            }
            let gx = (fx % grid - grid / 2.0).abs();
            let dd = (gx * gx + gy * gy).sqrt();
            if dd < dot + 0.5 {
                let cov = (dot + 0.5 - dd).min(1.0);
                for v in &mut rgb {
                    *v += 9.0 * cov;
                }
            }
            // Cheap ordered noise (+-0.5) to break up gradient bands.
            let mut hsh = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
            hsh ^= hsh >> 15;
            let n = (hsh.wrapping_mul(0x2c1b_3c6d) >> 28) as f32 / 15.0 - 0.5;
            px[0] = (rgb[2] + n).clamp(0.0, 255.0) as u8;
            px[1] = (rgb[1] + n).clamp(0.0, 255.0) as u8;
            px[2] = (rgb[0] + n).clamp(0.0, 255.0) as u8;
            px[3] = 255;
        }
    }
}

struct Metrics {
    text: f32,
    chip: f32,
    chip_h: f32,
    chip_pad: f32,
    chip_gap: f32,
    row_h: f32,
    head: f32,
    head_gap: f32,
    key_gap: f32,
    col_gap: f32,
}

impl Metrics {
    fn new(u: f32) -> Self {
        Metrics {
            text: 22.0 * u,
            chip: 17.0 * u,
            chip_h: 34.0 * u,
            chip_pad: 12.0 * u,
            chip_gap: 7.0 * u,
            row_h: 50.0 * u,
            head: 15.0 * u,
            head_gap: 64.0 * u,
            key_gap: 24.0 * u,
            col_gap: 110.0 * u,
        }
    }
}

struct Col {
    keys_w: f32,
    desc_w: f32,
    h: f32,
}

fn chips_width(f: &Fonts, m: &Metrics, chips: &[String]) -> f32 {
    let mut w = 0.0;
    for (i, c) in chips.iter().enumerate() {
        if i > 0 {
            w += m.chip_gap;
        }
        w += chip_w(f, m, c);
    }
    w
}

fn chip_w(f: &Fonts, m: &Metrics, label: &str) -> f32 {
    (text_width(&f.mono, m.chip, label) + 2.0 * m.chip_pad).max(m.chip_h)
}

fn spaced(c: &mut Canvas, font: &FontVec, size: f32, x: f32, cy: f32, s: &str, sp: f32, col: Rgba) {
    let mut pen = x;
    let mut b = [0u8; 4];
    for ch in s.chars() {
        let g = ch.encode_utf8(&mut b);
        c.text(font, size, pen, cy, g, col);
        pen += text_width(font, size, g) + sp;
    }
}

fn spaced_width(font: &FontVec, size: f32, s: &str, sp: f32) -> f32 {
    let n = s.chars().count() as f32;
    text_width(font, size, s) + sp * (n - 1.0).max(0.0)
}

pub fn paint(c: &mut Canvas, f: &Fonts, groups: &[Group], top_inset: f32) {
    let u = c.h as f32 / 1440.0;
    background(c, u);
    let m = Metrics::new(u);

    let cols: Vec<Col> = groups
        .iter()
        .map(|g| Col {
            keys_w: g
                .rows
                .iter()
                .map(|r| chips_width(f, &m, &r.chips))
                .fold(0.0, f32::max),
            desc_w: g
                .rows
                .iter()
                .map(|r| text_width(&f.sans, m.text, &r.desc))
                .fold(0.0, f32::max),
            h: m.head_gap + g.rows.len() as f32 * m.row_h,
        })
        .collect();
    let col_w = |c: &Col| c.keys_w + m.key_gap + c.desc_w;

    // One line of columns if it fits in 92% of the width, else two.
    let total = |cs: &[Col]| {
        cs.iter().map(col_w).sum::<f32>() + m.col_gap * (cs.len().saturating_sub(1)) as f32
    };
    let lines: Vec<&[Col]> = if total(&cols) <= c.w as f32 * 0.92 || cols.len() < 2 {
        vec![&cols[..]]
    } else {
        let (a, b) = cols.split_at(cols.len().div_ceil(2));
        vec![a, b]
    };

    let title_h = 150.0 * u;
    let line_gap = 70.0 * u;
    let body_h: f32 = lines
        .iter()
        .map(|l| l.iter().map(|c| c.h).fold(0.0, f32::max))
        .sum::<f32>()
        + line_gap * (lines.len() - 1) as f32;
    let block_h = title_h + body_h;
    let avail = c.h as f32 - top_inset;
    let mut y = top_inset + ((avail - block_h) / 2.0).max(40.0 * u);
    let left = (c.w as f32 - lines.iter().map(|l| total(l)).fold(0.0, f32::max)) / 2.0;

    // Title, aligned with the left edge of the columns.
    spaced(c, &f.mono, 15.0 * u, left, y + 10.0 * u, "CLAUDE OS", 5.0 * u, accent(0.0, 0.9));
    c.text(&f.sans, 54.0 * u, left - 3.0 * u, y + 62.0 * u, "Keybinds", TEXT);
    let tw = text_width(&f.sans, 54.0 * u, "Keybinds");
    c.text(
        &f.sans,
        19.0 * u,
        left + tw + 22.0 * u,
        y + 66.0 * u,
        "read live from Hyprland",
        DIM,
    );
    y += title_h;

    let n = groups.len().max(2) as f32 - 1.0;
    let mut gi = 0;
    for line in &lines {
        let mut x = left;
        let line_h = line.iter().map(|c| c.h).fold(0.0, f32::max);
        for col in line.iter() {
            let g = &groups[gi];
            let t = gi as f32 / n;
            let w = col_w(col);
            // Header: small spaced caps in the border gradient, hairline under.
            let title = g.title.to_uppercase();
            spaced(c, &f.mono, m.head, x, y + m.head / 2.0, &title, 3.5 * u, accent(t, 0.95));
            let hw = spaced_width(&f.mono, m.head, &title, 3.5 * u);
            c.round_rect(x + hw + 16.0 * u, y + m.head / 2.0 - 0.75 * u, (w - hw - 16.0 * u).max(0.0), 1.5 * u, 0.75 * u, accent(t, 0.22));

            let mut ry = y + m.head_gap;
            for r in &g.rows {
                let cy = ry + m.chip_h / 2.0;
                // Chips right-aligned to the key column so descriptions line up.
                let mut cx = x + col.keys_w - chips_width(f, &m, &r.chips);
                let last = r.chips.len().saturating_sub(1);
                for (i, label) in r.chips.iter().enumerate() {
                    let cw = chip_w(f, &m, label);
                    let is_key = i == last;
                    let edge = if is_key { accent(t, 0.35) } else { CHIP_EDGE };
                    let fill = if is_key { KEY_FILL } else { CHIP_FILL };
                    let rr = 8.0 * u;
                    c.round_rect(cx, ry, cw, m.chip_h, rr, edge);
                    let bw = 1.2 * u;
                    c.round_rect(cx + bw, ry + bw, cw - 2.0 * bw, m.chip_h - 2.0 * bw, rr - bw, fill);
                    let lw = text_width(&f.mono, m.chip, label);
                    let col = if is_key { TEXT } else { MOD_TEXT };
                    c.text(&f.mono, m.chip, cx + (cw - lw) / 2.0, cy, label, col);
                    cx += cw + m.chip_gap;
                }
                c.text(&f.sans, m.text, x + col.keys_w + m.key_gap, cy, &r.desc, TEXT);
                ry += m.row_h;
            }
            x += w + m.col_gap;
            gi += 1;
        }
        y += line_h + line_gap;
    }
}
