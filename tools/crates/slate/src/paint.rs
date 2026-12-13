//! Drawing the desktop in the Instrument look: each item a glyph over its name on a
//! square cell, nothing behind it but the wallpaper. The name sits on an opaque chip
//! (legible over any wallpaper), selection is the accent wash with the 2 px marker,
//! hover and drop targets get corner ticks, menus are flat opaque sheets.

use ab_glyph::FontVec;
use ink::draw::{Canvas, Rgba, text_width};
use ink::theme::Theme;

use crate::items::{Item, Kind};

/// A cell, the margin around the grid, the glyph and the name, in logical pixels.
pub const CELL: (f32, f32) = (96.0, 108.0);
pub const PAD: f32 = 12.0;
const GLYPH: f32 = 42.0;
const NAME: f32 = 13.0;
pub const ROW: f32 = 34.0;
pub const MENU_W: f32 = 240.0;

/// A menu row: what it does and its label.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Open,
    Rename,
    Trash,
    NewFolder,
    Terminal,
    Files,
    SortName,
    SortType,
    SortDate,
    Free,
}

impl Act {
    pub fn label(self, free: bool) -> &'static str {
        match self {
            Act::Open => "Open",
            Act::Rename => "Rename",
            Act::Trash => "Move to trash",
            Act::NewFolder => "New folder",
            Act::Terminal => "Terminal here",
            Act::Files => "Open Desktop folder",
            Act::SortName => "Sort by name",
            Act::SortType => "Sort by type",
            Act::SortDate => "Sort by date",
            Act::Free if free => "Tile windows here",
            Act::Free => "Free windows here",
        }
    }
}

pub struct Menu {
    /// Top left, logical.
    pub at: (f32, f32),
    pub rows: Vec<Act>,
    pub hover: Option<usize>,
}

impl Menu {
    pub fn row_at(&self, (x, y): (f32, f32)) -> Option<usize> {
        let (mx, my) = self.at;
        (x >= mx && x < mx + MENU_W && y >= my)
            .then(|| ((y - my) / ROW) as usize)
            .filter(|&i| i < self.rows.len())
    }
}

/// What one frame shows.
pub struct View<'a> {
    pub items: &'a [Item],
    pub sel: &'a [bool],
    pub hover: Option<usize>,
    pub focus: Option<usize>,
    /// The item a drop would land in (a folder or a shortcut).
    pub target: Option<usize>,
    /// The cells a drag of our own items would land on.
    pub ghosts: &'a [(u16, u16)],
    pub band: Option<(f32, f32, f32, f32)>,
    pub menu: Option<&'a Menu>,
    pub free: bool,
    pub rename: Option<(usize, &'a str)>,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    /// Device pixels per logical pixel.
    pub unit: f32,
}

/// A cell's rectangle, logical.
pub fn cell_rect((c, r): (u16, u16)) -> (f32, f32, f32, f32) {
    let k = ink::a11y::text();
    (
        PAD + c as f32 * CELL.0 * k,
        PAD + r as f32 * CELL.1 * k,
        CELL.0 * k,
        CELL.1 * k,
    )
}

/// The cell under a logical point (may be off the grid).
pub fn cell_at((x, y): (f32, f32)) -> (u16, u16) {
    let k = ink::a11y::text();
    let f = |v: f32, s: f32| ((v - PAD) / (s * k)).floor().clamp(0.0, 4000.0) as u16;
    (f(x, CELL.0), f(y, CELL.1))
}

/// Break `s` into lines at most `w` wide (at spaces, dashes, dots or underscores when
/// it can, else anywhere); past `max` lines the last one ends in an ellipsis.
pub fn wrap(font: &FontVec, size: f32, s: &str, w: f32, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest: Vec<char> = s.chars().collect();
    while !rest.is_empty() {
        let mut n = rest.len();
        while n > 1 && text_width(font, size, &rest[..n].iter().collect::<String>()) > w {
            n -= 1;
        }
        if n < rest.len()
            && let Some(b) = rest[..n].iter().rposition(|c| " -_.".contains(*c))
            && b > 0
        {
            n = b + 1;
        }
        if lines.len() + 1 == max && n < rest.len() {
            let mut l: String = rest[..n].iter().collect();
            while !l.is_empty() && text_width(font, size, &format!("{l}…")) > w {
                l.pop();
            }
            lines.push(format!("{}…", l.trim_end()));
            return lines;
        }
        lines.push(rest[..n].iter().collect::<String>().trim_end().to_owned());
        rest.drain(..n);
    }
    lines
}

pub fn paint(c: &mut Canvas, v: &View) {
    let u = v.unit;
    let k = ink::a11y::text();
    let t = v.t;
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let th = u.round().max(1.0);
    for (i, it) in v.items.iter().enumerate() {
        let (x, y, w, h) = cell_rect(it.cell);
        let (x, y, w, h) = (x * u, y * u, w * u, h * u);
        let (sel, target) = (v.sel.get(i) == Some(&true), v.target == Some(i));
        let inset = 3.0 * u;
        let tile = (x + inset, y + inset, w - 2.0 * inset, h - 2.0 * inset);
        if sel || target {
            c.solid(tile.0, tile.1, tile.2, tile.3, Rgba::hex(t.accent, 0.14));
        }
        if sel {
            c.solid(tile.0, tile.1, 2.0 * th, tile.3, Rgba::hex(t.accent, 1.0));
        }
        if target || v.focus == Some(i) {
            c.ticks(tile, 8.0 * u, th, Rgba::hex(t.accent, 1.0));
        } else if v.hover == Some(i) {
            c.ticks(tile, 8.0 * u, th, Rgba::hex(t.fg, 0.8));
        }
        let gs = GLYPH * k * u;
        let g = it.glyph.to_string();
        let gc = match it.kind {
            Kind::Dir => t.accent,
            Kind::App => t.text,
            Kind::File => t.fg,
        };
        c.text(
            v.font,
            gs,
            x + (w - text_width(v.font, gs, &g)) / 2.0,
            y + 34.0 * k * u,
            &g,
            Rgba::hex(gc, 1.0),
        );
        let ns = NAME * k * u;
        let lh = ns * 1.35;
        let top = y + 66.0 * k * u;
        let lw = w - 12.0 * u;
        if let Some((_, typed)) = v.rename.filter(|r| r.0 == i) {
            // The rename field: an opaque strip with the text and a caret.
            let tw = text_width(v.font, ns, typed);
            let fw = (tw + 12.0 * u).clamp(lw, lw * 2.4);
            let fx = x + (w - fw) / 2.0;
            c.solid(fx, top - lh / 2.0, fw, lh + 4.0 * u, Rgba::hex(t.bg, 1.0));
            c.ticks(
                (fx, top - lh / 2.0, fw, lh + 4.0 * u),
                6.0 * u,
                th,
                Rgba::hex(t.accent, 1.0),
            );
            let tx = fx + 6.0 * u + (fw - 12.0 * u - tw).min(0.0);
            c.text(v.font, ns, tx, top + 2.0 * u, typed, Rgba::hex(t.text, 1.0));
            c.solid(
                tx + tw + u,
                top - ns / 2.0,
                2.0 * th,
                ns + 4.0 * u,
                Rgba::hex(t.accent, 1.0),
            );
            continue;
        }
        let lines = wrap(v.font, ns, &it.label, lw, if sel { 4 } else { 2 });
        for (n, l) in lines.iter().enumerate() {
            let tw = text_width(v.font, ns, l);
            let cy = top + n as f32 * lh;
            let (chip, ink) = if sel {
                (t.accent, t.bg)
            } else {
                (t.bg, t.text)
            };
            c.solid(
                x + (w - tw) / 2.0 - 4.0 * u,
                cy - lh / 2.0,
                tw + 8.0 * u,
                lh,
                Rgba::hex(chip, 1.0),
            );
            c.text(v.font, ns, x + (w - tw) / 2.0, cy, l, Rgba::hex(ink, 1.0));
        }
    }
    for &g in v.ghosts {
        let (x, y, w, h) = cell_rect(g);
        let i = 3.0;
        c.ticks(
            (
                (x + i) * u,
                (y + i) * u,
                (w - 2.0 * i) * u,
                (h - 2.0 * i) * u,
            ),
            8.0 * u,
            th,
            Rgba::hex(t.accent, 1.0),
        );
    }
    if let Some((x, y, w, h)) = v.band {
        let r = (x * u, y * u, w * u, h * u);
        c.solid(r.0, r.1, r.2, r.3, Rgba::hex(t.accent, 0.10));
        c.ticks(r, 8.0 * u, th, Rgba::hex(t.accent, 1.0));
    }
    if let Some(m) = v.menu {
        let (x, y) = (m.at.0 * u, m.at.1 * u);
        let (w, h) = (MENU_W * u, m.rows.len() as f32 * ROW * u);
        c.solid(x, y, w, h, Rgba::hex(t.bg, 1.0));
        c.ticks((x, y, w, h), 10.0 * u, th, Rgba::hex(t.dim, 1.0));
        for (i, a) in m.rows.iter().enumerate() {
            let ry = y + i as f32 * ROW * u;
            if m.hover == Some(i) {
                c.solid(x, ry, w, ROW * u, Rgba::hex(t.accent, 0.14));
                c.solid(x, ry, 2.0 * th, ROW * u, Rgba::hex(t.accent, 1.0));
            }
            let col = if *a == Act::Trash { t.red } else { t.text };
            c.caps(
                v.font,
                11.5 * u,
                x + 16.0 * u,
                ry + ROW * u / 2.0,
                a.label(v.free),
                Rgba::hex(col, 1.0),
            );
        }
    }
}

/// The picture under the pointer while items are dragged: the first one's glyph on an
/// opaque square, with a count when there are more.
pub fn ghost(c: &mut Canvas, t: &Theme, font: &FontVec, it: &Item, more: usize, u: f32) {
    let (w, h) = (c.w as f32, c.h as f32);
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    c.solid(0.0, 0.0, w, h, Rgba::hex(t.bg, 1.0));
    c.ticks(
        (0.0, 0.0, w, h),
        8.0 * u,
        u.round().max(1.0),
        Rgba::hex(t.accent, 1.0),
    );
    let g = it.glyph.to_string();
    let gs = 34.0 * u;
    c.text(
        font,
        gs,
        (w - text_width(font, gs, &g)) / 2.0,
        h / 2.0,
        &g,
        Rgba::hex(t.text, 1.0),
    );
    if more > 0 {
        let s = format!("+{more}");
        let ns = 11.0 * u;
        let tw = text_width(font, ns, &s);
        c.solid(
            w - tw - 8.0 * u,
            0.0,
            tw + 8.0 * u,
            16.0 * u,
            Rgba::hex(t.accent, 1.0),
        );
        c.text(
            font,
            ns,
            w - tw - 4.0 * u,
            8.0 * u,
            &s,
            Rgba::hex(t.bg, 1.0),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wraps() {
        let Some(f) = ink::font("") else { return };
        let l = super::wrap(&f, 13.0, "quarterly report final.pdf", 80.0, 2);
        assert!(l.len() == 2 && l[1].ends_with('…'), "{l:?}");
        assert_eq!(super::wrap(&f, 13.0, "a.txt", 80.0, 2), ["a.txt"]);
    }
}
