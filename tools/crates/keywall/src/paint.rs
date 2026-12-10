//! Lays out the keybind groups over a dark gradient. Everything is sized
//! from the output height (unit `u` = height / 1440), so it scales to any
//! resolution; columns wrap to two rows when the screen is too narrow.

use ab_glyph::FontVec;

use crate::binds::Group;
use crate::draw::{Canvas, Rgba, text_width};
use crate::theme::{Theme, rgb};

pub struct Fonts {
    pub sans: FontVec,
    pub mono: FontVec,
}

/// Opaque background: vertical gradient and the accent gradient as two faint glows,
/// bright ultramarine falling from the top left, deep pigment pooling bottom right.
/// Dithered to avoid banding.
fn background(c: &mut Canvas, th: &Theme) {
    let (w, h) = (c.w as f32, c.h as f32);
    let (top, bot) = (rgb(th.top), rgb(th.bottom));
    let n = |c: u32| {
        let (r, g, b) = rgb(c);
        (r / 255.0, g / 255.0, b / 255.0)
    };
    let glows = [
        (w * 0.12, h * 0.10, h * 0.95, n(th.a1), 0.12),
        (w * 0.90, h * 0.95, h * 0.85, n(th.a2), 0.16),
    ];
    for y in 0..c.h {
        let fy = y as f32 + 0.5;
        let t = fy / h;
        let base = [
            top.0 + (bot.0 - top.0) * t,
            top.1 + (bot.1 - top.1) * t,
            top.2 + (bot.2 - top.2) * t,
        ];
        let row = &mut c.buf[y * c.w * 4..(y + 1) * c.w * 4];
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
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
            // Cheap ordered noise (+-0.5) to break up gradient bands.
            let mut hsh =
                (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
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
            head: 19.0 * u,
            head_gap: 52.0 * u,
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

pub fn paint(c: &mut Canvas, f: &Fonts, th: &Theme, groups: &[Group], top_inset: f32) {
    let u = c.h as f32 / 1440.0;
    background(c, th);
    let (text_c, dim) = (Rgba::hex(th.text, 0.92), Rgba::hex(th.dim, 1.0));
    // Chips are glass tints, no outlines: modifiers quiet, the key a little brighter.
    let mod_text = Rgba::hex(th.mods, 0.9);
    let (chip_fill, key_fill) = (Rgba::hex(th.text, 0.04), Rgba::hex(th.text, 0.09));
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

    let title_h = 120.0 * u;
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

    // Title, aligned with the left edge of the columns. Nothing else up top.
    c.text(
        &f.sans,
        40.0 * u,
        left - 2.0 * u,
        y + 24.0 * u,
        "Keybinds",
        text_c,
    );
    y += title_h;

    let mut gi = 0;
    for line in &lines {
        let mut x = left;
        let line_h = line.iter().map(|c| c.h).fold(0.0, f32::max);
        for col in line.iter() {
            let g = &groups[gi];
            let w = col_w(col);
            // Header: the group's name, quiet; no rule under it.
            c.text(&f.sans, m.head, x, y + m.head / 2.0, g.title, dim);

            let mut ry = y + m.head_gap;
            for r in &g.rows {
                let cy = ry + m.chip_h / 2.0;
                // Chips right-aligned to the key column so descriptions line up.
                let mut cx = x + col.keys_w - chips_width(f, &m, &r.chips);
                let last = r.chips.len().saturating_sub(1);
                for (i, label) in r.chips.iter().enumerate() {
                    let cw = chip_w(f, &m, label);
                    let is_key = i == last;
                    let fill = if is_key { key_fill } else { chip_fill };
                    c.rect(cx, ry, cw, m.chip_h, fill);
                    let lw = text_width(&f.mono, m.chip, label);
                    let col = if is_key { text_c } else { mod_text };
                    c.text(&f.mono, m.chip, cx + (cw - lw) / 2.0, cy, label, col);
                    cx += cw + m.chip_gap;
                }
                c.text(
                    &f.sans,
                    m.text,
                    x + col.keys_w + m.key_gap,
                    cy,
                    &r.desc,
                    text_c,
                );
                ry += m.row_h;
            }
            x += w + m.col_gap;
            gi += 1;
        }
        y += line_h + line_gap;
    }
}
