//! Text through cosmic-text: shaping, wrapping, fallback (emoji, CJK,
//! symbols), editing; glyphs rasterised by swash and blended on the CPU.
//! Only the system's sans, mono and fallback faces are loaded (asked from
//! fontconfig), not every font on the disk.

use std::collections::HashMap;
use std::process::{Command, Stdio};

use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap,
};

use crate::draw::{Canvas, Rgba};

pub struct Fonts {
    pub fs: FontSystem,
    pub cache: SwashCache,
    labels: HashMap<(String, u32, u8, u32), Buffer>,
}

/// What a label looks like: monospace, bold.
pub const MONO: u8 = 1;
pub const STRONG: u8 = 2;

pub fn color(c: u32, a: f32) -> Color {
    Color::rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, (a * 255.0) as u8)
}

pub fn attrs(c: u32, a: f32, how: u8) -> Attrs<'static> {
    let mut at = Attrs::new().color(color(c, a));
    if how & MONO != 0 {
        at = at.family(Family::Monospace);
    }
    if how & STRONG != 0 {
        at = at.weight(Weight::SEMIBOLD);
    }
    at
}

impl Fonts {
    pub fn load() -> Self {
        // One fc-match per face, all at once.
        let q = [
            "sans-serif",
            "monospace",
            "sans-serif:bold",
            "sans-serif:semibold",
            "sans-serif:italic",
            "monospace:bold",
            "monospace:italic",
            "emoji",
            "Noto Sans Symbols",
            "Noto Sans Symbols 2",
            "Noto Sans Math",
            "Noto Sans CJK JP",
        ];
        let kids: Vec<_> = q
            .iter()
            .filter_map(|p| {
                Command::new("fc-match")
                    .args(["-f", "%{file}", p])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
            })
            .collect();
        let files: Vec<String> = kids
            .into_iter()
            .filter_map(|k| String::from_utf8(k.wait_with_output().ok()?.stdout).ok())
            .collect();
        let mut db = cosmic_text::fontdb::Database::new();
        let family = |f: &str, db: &mut cosmic_text::fontdb::Database| {
            let before = db.len();
            if db.load_font_file(f).is_err() {
                return None;
            }
            db.faces()
                .nth(before)
                .and_then(|x| x.families.first().map(|n| n.0.clone()))
        };
        let mut seen = Vec::new();
        let mut names = Vec::new();
        for f in &files {
            if !f.is_empty() && !seen.contains(f) {
                seen.push(f.clone());
                names.push(family(f, &mut db));
            } else {
                names.push(None);
            }
        }
        if db.is_empty() {
            db.load_system_fonts();
        }
        if let Some(Some(n)) = names.first() {
            db.set_sans_serif_family(n.clone());
        }
        if let Some(Some(n)) = names.get(1) {
            db.set_monospace_family(n.clone());
        }
        let locale = std::env::var("LANG")
            .ok()
            .and_then(|l| l.split('.').next().map(|l| l.replace('_', "-")))
            .filter(|l| !l.is_empty() && l != "C")
            .unwrap_or_else(|| "en-US".into());
        Fonts {
            fs: FontSystem::new_with_locale_and_db(locale, db),
            cache: SwashCache::new(),
            labels: HashMap::new(),
        }
    }

    /// Forget rasterised glyphs and labels (after a zoom or theme change).
    pub fn reset(&mut self) {
        self.cache = SwashCache::new();
        self.labels.clear();
    }

    /// Lay out styled spans in `width` (None: one line per paragraph).
    pub fn layout(
        &mut self,
        spans: &[(&str, Attrs)],
        m: Metrics,
        width: Option<f32>,
        wrap: Wrap,
    ) -> Buffer {
        let mut b = Buffer::new(&mut self.fs, m);
        b.set_wrap(wrap);
        b.set_size(width, None);
        let def = spans.first().map_or(Attrs::new(), |s| s.1.clone());
        b.set_rich_text(
            spans.iter().map(|(t, a)| (*t, a.clone())),
            &def,
            Shaping::Advanced,
            None,
        );
        b.shape_until_scroll(&mut self.fs, false);
        b
    }

    fn key(s: &str, size: f32, how: u8, col: u32, a: f32) -> (String, u32, u8, u32) {
        (s.to_owned(), size.to_bits(), how, col | ((a * 255.0) as u32) << 24)
    }

    /// A one-line label, laid out once and cached; returns its width.
    fn label(&mut self, key: &(String, u32, u8, u32)) -> f32 {
        if self.labels.len() > 600 {
            self.labels.clear();
        }
        if !self.labels.contains_key(key) {
            let size = f32::from_bits(key.1);
            let m = Metrics::new(size, (size * 1.3).ceil());
            let at = attrs(key.3 & 0xffffff, (key.3 >> 24) as f32 / 255.0, key.2);
            let b = self.layout(&[(&key.0, at)], m, None, Wrap::None);
            self.labels.insert(key.clone(), b);
        }
        width(&self.labels[key])
    }

    /// Draw `b` with its top left at (x, y).
    pub fn draw(&mut self, c: &mut Canvas, b: &mut Buffer, x: f32, y: f32) {
        blit(&mut self.fs, &mut self.cache, c, b, x, y);
    }

    /// A label drawn with its left edge at x, centred on cy; returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        c: &mut Canvas,
        s: &str,
        x: f32,
        cy: f32,
        size: f32,
        how: u8,
        col: u32,
        a: f32,
    ) -> f32 {
        let key = Self::key(s, size, how, col, a);
        let w = self.label(&key);
        let b = self.labels.get_mut(&key).unwrap();
        blit(&mut self.fs, &mut self.cache, c, b, x, cy - (size * 1.3).ceil() / 2.0);
        w
    }

    pub fn measure(&mut self, s: &str, size: f32, how: u8) -> f32 {
        self.label(&Self::key(s, size, how, 0, 1.0))
    }
}

fn blit(fs: &mut FontSystem, cache: &mut SwashCache, c: &mut Canvas, b: &mut Buffer, x: f32, y: f32) {
    let (ox, oy) = (x.round() as i32, y.round() as i32);
    if oy > c.clip.3 || oy + height(b) as i32 <= c.clip.1 {
        return;
    }
    b.draw(fs, cache, color(0xffffff, 1.0), |gx, gy, w, h, col| {
        let rgba = Rgba(
            col.r() as f32 / 255.0,
            col.g() as f32 / 255.0,
            col.b() as f32 / 255.0,
            1.0,
        );
        let cov = col.a() as f32 / 255.0;
        for yy in 0..h as i32 {
            for xx in 0..w as i32 {
                c.blend(ox + gx + xx, oy + gy + yy, rgba, cov);
            }
        }
    });
}

pub fn width(b: &Buffer) -> f32 {
    b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

pub fn height(b: &Buffer) -> f32 {
    b.layout_runs()
        .last()
        .map_or(0.0, |r| r.line_top + r.line_height)
}

pub fn italic(a: Attrs<'static>) -> Attrs<'static> {
    a.style(Style::Italic)
}
