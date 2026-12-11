//! Drawing the palette: the prompt, the results with their matched letters lit,
//! the preview of the selected one, and the filter and key strip at the foot.
//! One frame from a [`View`]; no state of its own.

use crate::items::{Detail, Item, Kind, TABS};
use ab_glyph::FontVec;
use aoskit::draw::{Canvas, Rgba, caps_width, text_width};
use aoskit::{Trace, theme};

/// Layout, in logical pixels: width, the list's width, the prompt row, a
/// result row, rows shown, the foot strip.
pub const W: f32 = 1120.0;
pub const LIST: f32 = 600.0;
pub const TOP: f32 = 64.0;
pub const ROW: f32 = 44.0;
pub const ROWS: usize = 10;
pub const FOOT: f32 = 36.0;
pub const PAD: f32 = 12.0;
pub const H: f32 = TOP + ROW * ROWS as f32 + FOOT;

/// A decoded picture, premultiplied BGRA, sized to fit the preview.
pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// What one frame shows.
pub struct View<'a> {
    pub t: &'a theme::Theme,
    pub font: &'a FontVec,
    /// Pixels per logical pixel.
    pub k: f32,
    pub query: &'a str,
    /// The results from the first shown row on, and which of them is selected.
    pub found: &'a [Item],
    pub sel: usize,
    pub sel_at: f32,
    pub tab_at: f32,
    pub tab: usize,
    /// Picking: the title in place of the search hint, and the empty text.
    pub pick: Option<(&'a str, &'a str)>,
    /// The selected item's preview and picture.
    pub detail: Option<&'a Detail>,
    pub thumb: Option<&'a Thumb>,
    /// What a question is about (Ctrl+Enter on an item).
    pub ctx: Option<&'a Item>,
    /// How far open the palette is (0..1), and its preview faded in.
    pub open: f32,
    pub fade: f32,
    /// Results and how long finding them took, in ms.
    pub count: usize,
    pub took: f32,
    /// Your agent: its name and colour; where its trace is in its beat.
    pub agent: Option<(&'a str, u32)>,
    pub beat: f32,
    /// Handing a question to the agent: its trace runs.
    pub sending: bool,
}

/// Fit `s` into `max` logical px at `size`, ending in "…" when cut.
pub fn fit(font: &FontVec, size: f32, s: &str, max: f32) -> String {
    if text_width(font, size, s) <= max {
        return s.into();
    }
    let mut o: String = s.into();
    while o.pop().is_some() && text_width(font, size, &(o.clone() + "…")) > max {}
    o + "…"
}

pub fn paint(c: &mut Canvas, v: &View) {
    let (t, k, f) = (v.t, v.k, v.font);
    let open = v.open.clamp(0.0, 1.0);
    // Unfolding: the prompt first, the rest slides open under it.
    let vh = TOP + (H - TOP) * open;
    c.panel(0, 0, c.w, c.h, Rgba(0.0, 0.0, 0.0, 0.0));
    c.panel(0, 0, c.w, (vh * k).round() as usize, Rgba::hex(t.bg, 1.0));
    let th = k.round().max(1.0);
    c.ticks(
        (0.0, 0.0, W * k, (vh * k).round()),
        (10.0 * k).round(),
        th,
        Rgba::hex(t.accent, 1.0),
    );
    let text = |c: &mut Canvas, size: f32, x: f32, cy: f32, s: &str, col: u32, a: f32| {
        c.text(f, size * k, x * k, cy * k, s, Rgba::hex(col, a))
    };
    let caps = |c: &mut Canvas, size: f32, x: f32, cy: f32, s: &str, col: u32, a: f32| {
        c.caps(f, size * k, x * k, cy * k, s, Rgba::hex(col, a)) / k
    };
    let hair = |c: &mut Canvas, x: f32, y: f32, w: f32, a: f32| {
        c.solid(x * k, y * k, w * k, th, Rgba::hex(t.fg, a))
    };
    let pane = v.detail.is_some();
    let lw = if pane { LIST } else { W };

    // ---- the prompt ----
    let cy = TOP / 2.0;
    text(c, 20.0, PAD + 12.0, cy, ">", t.accent, 1.0);
    let mut qx = PAD + 12.0 + text_width(f, 20.0, "> ");
    // A question's subject: a solid chip before the cursor.
    if let Some(it) = v.ctx {
        let label = fit(f, 11.0, &format!("@ {}", it.title.to_uppercase()), 220.0);
        let w = caps_width(f, 11.0, &label) + 20.0;
        c.solid(
            qx * k,
            (cy - 13.0) * k,
            w * k,
            26.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
        caps(c, 11.0, qx + 10.0, cy, &label, t.bg, 1.0);
        qx += w + 10.0;
    }
    // Right: how many, and how fast (the picker's title instead).
    let stat = match v.pick {
        Some(_) => String::new(),
        None if v.took > 0.0 => format!("{} · {:.1} ms", v.count, v.took),
        None => String::new(),
    };
    let sw = caps_width(f, 10.5, &stat);
    caps(c, 10.5, W - PAD - 14.0 - sw, cy, &stat, t.dim, 0.9);
    let room = W - PAD - 40.0 - sw - qx;
    if v.query.is_empty() {
        let hint = match (v.pick, v.ctx, v.agent) {
            (Some(p), _, _) => p.0.to_string(),
            (_, Some(_), Some(a)) => format!("Ask {} about it", a.0),
            (_, _, Some(a)) => format!("Search, or ask {}", a.0),
            _ => "Search apps, windows, settings, files".into(),
        };
        text(c, 20.0, qx, cy, &fit(f, 20.0, &hint, room), t.dim, 0.8);
        c.solid(
            qx * k,
            (cy - 13.0) * k,
            2.0 * k,
            26.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
    } else {
        // Long queries show their end, where the typing is.
        let mut q = v.query;
        while text_width(f, 20.0, q) > room {
            let mut it = q.chars();
            it.next();
            q = it.as_str();
        }
        text(c, 20.0, qx, cy, q, t.text, 1.0);
        let x = qx + text_width(f, 20.0, q) + 2.0;
        c.solid(
            x * k,
            (cy - 13.0) * k,
            2.0 * k,
            26.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
    }
    if open < 0.02 {
        return;
    }
    hair(c, 0.0, TOP, W, 0.08);

    // ---- the preview pane: darker ink on a hairline grid ----
    let foot = vh - FOOT;
    if pane {
        let (x, y, w, h) = (
            LIST * k,
            (TOP * k) + th,
            (W - LIST) * k,
            (foot - TOP) * k - th,
        );
        c.solid(x, y, w, h, Rgba::hex(t.dark, 1.0));
        c.grid((x, y, w, h), 24.0 * k, th, Rgba::hex(t.fg, 0.035));
    }

    // ---- the results ----
    let rows = (((foot - TOP) / ROW).ceil() as usize).min(ROWS);
    if v.found.is_empty() {
        let none = match v.pick {
            Some((_, e)) if v.query.is_empty() && !e.is_empty() => e,
            _ => "Nothing matches",
        };
        text(c, 15.0, PAD + 56.0, TOP + ROW / 2.0, none, t.dim, open);
    } else {
        let sy = TOP + v.sel_at.clamp(0.0, (ROWS - 1) as f32) * ROW;
        if sy + ROW <= foot {
            let sel = (0.0, sy * k, lw * k, ROW * k);
            c.solid(sel.0, sel.1, sel.2, sel.3, Rgba::hex(t.accent, 0.14));
            c.solid(sel.0, sel.1, 2.0 * k, sel.3, Rgba::hex(t.accent, 1.0));
        }
    }
    let tx = PAD + 56.0;
    for (r, it) in v.found.iter().take(rows).enumerate() {
        // Each row slides up into place a beat after the one above.
        let a = ((open - r as f32 * 0.045) / 0.55).clamp(0.0, 1.0);
        let cy = TOP + r as f32 * ROW + ROW / 2.0 + (1.0 - a) * 10.0;
        if a <= 0.0 || cy + ROW / 2.0 > foot + 1.0 {
            continue;
        }
        let selected = r == v.sel;
        let agent = v.agent.map_or(t.accent, |g| g.1);
        // Left: what kind of thing, in three letters.
        let tag_col = match it.kind {
            Kind::Agent => agent,
            Kind::Calc => t.accent,
            _ => t.dim,
        };
        caps(c, 10.0, PAD + 14.0, cy, it.kind.tag(), tag_col, a * 0.9);
        // Right: a keybind's combo, a module's ON/OFF, an agent's trace.
        let rw = match (it.kind, it.hint.as_str()) {
            (Kind::Agent, _) => {
                let w = 64.0;
                let x = lw - PAD - 14.0 - w;
                let kind = match (v.sending, selected) {
                    (true, true) => Trace::Run,
                    _ => Trace::Think,
                };
                let ph = if selected { v.beat } else { 0.0 };
                c.trace(
                    (x * k, (cy - 9.0) * k, w * k, 18.0 * k),
                    kind,
                    ph,
                    1.5 * k,
                    Rgba::hex(agent, a),
                );
                w
            }
            (_, "ON") => {
                let w = caps_width(f, 10.0, "ON") + 14.0;
                let x = lw - PAD - 14.0 - w;
                c.solid(
                    x * k,
                    (cy - 10.0) * k,
                    w * k,
                    20.0 * k,
                    Rgba::hex(t.accent, a),
                );
                caps(c, 10.0, x + 7.0, cy, "ON", t.bg, a);
                w
            }
            (_, "OFF") => {
                let w = caps_width(f, 10.0, "OFF");
                caps(c, 10.0, lw - PAD - 21.0 - w, cy, "OFF", t.dim, a);
                w + 7.0
            }
            (_, "") => 0.0,
            (_, h) => {
                let w = text_width(f, 12.5, h);
                text(c, 12.5, lw - PAD - 14.0 - w, cy, h, t.dim, 0.9 * a);
                w
            }
        };
        let max = lw - tx - PAD - 28.0 - rw;
        let title = fit(f, 16.0, &it.title, max * 0.75);
        lit(c, v, tx, cy, &title, it.hit, a);
        let tw = text_width(f, 16.0, &title) + 12.0;
        if !it.sub.is_empty() && tw < max - 40.0 {
            let sub = fit(f, 13.0, &it.sub.replace('\n', " "), max - tw);
            text(c, 13.0, tx + tw, cy + 1.0, &sub, t.dim, 0.85 * a);
        }
    }

    // ---- the preview ----
    if let (Some(d), Some(it)) = (v.detail, v.ctx.or(v.found.get(v.sel))) {
        preview(c, v, d, it, foot);
    }

    // ---- the foot: filters left, what the keys do right ----
    hair(c, 0.0, foot, W, 0.08);
    let fy = foot + FOOT / 2.0;
    let fs = 10.0;
    if v.pick.is_none() && v.ctx.is_none() {
        let widths: Vec<f32> = TABS.iter().map(|t| caps_width(f, fs, t.1) + 16.0).collect();
        let at = |i: f32| -> (f32, f32) {
            let i0 = (i.floor() as usize).min(TABS.len() - 1);
            let i1 = (i0 + 1).min(TABS.len() - 1);
            let fr = i - i0 as f32;
            let x0: f32 = PAD + widths[..i0].iter().sum::<f32>();
            let x1: f32 = PAD + widths[..i1].iter().sum::<f32>();
            (
                x0 + (x1 - x0) * fr,
                widths[i0] + (widths[i1] - widths[i0]) * fr,
            )
        };
        let (mx, mw) = at(v.tab_at.clamp(0.0, (TABS.len() - 1) as f32));
        c.solid(
            mx * k,
            (fy - 10.0) * k,
            mw * k,
            20.0 * k,
            Rgba::hex(t.accent, 1.0),
        );
        let mut x = PAD;
        for (i, tb) in TABS.iter().enumerate() {
            let col = if i == v.tab { t.bg } else { t.dim };
            caps(c, fs, x + 8.0, fy, tb.1, col, 1.0);
            x += widths[i];
        }
    } else if v.ctx.is_some() {
        caps(c, fs, PAD + 8.0, fy, "Esc drops the subject", t.dim, 1.0);
    }
    let Some(d) = v.detail else { return };
    let verb = match (v.ctx, v.agent) {
        (Some(_), Some(a)) => format!("Ask {}", a.0),
        _ => d.verb.to_string(),
    };
    let mut keys: Vec<(&str, String)> = vec![("Enter", verb)];
    if v.ctx.is_none()
        && v.pick.is_none()
        && let Some(a) = v.agent
        && v.found.get(v.sel).is_some_and(|i| i.kind != Kind::Agent)
    {
        keys.push(("Ctrl Enter", format!("Ask {}", a.0)));
    }
    if let Some(a) = d.alt.as_ref().filter(|_| v.ctx.is_none()) {
        keys.push(("Alt Enter", a.0.to_string()));
    }
    let mut x = W - PAD - 8.0;
    for (key, what) in keys.iter().rev() {
        let ww = caps_width(f, fs, what);
        x -= ww;
        caps(c, fs, x, fy, what, t.fg, 1.0);
        let kw = caps_width(f, 9.0, key) + 12.0;
        x -= kw + 8.0;
        c.solid(
            x * k,
            (fy - 9.0) * k,
            kw * k,
            18.0 * k,
            Rgba::hex(t.light, 1.0),
        );
        caps(c, 9.0, x + 6.0, fy, key, t.text, 1.0);
        x -= 18.0;
    }
}

/// A title with the letters the query matched in the accent, underlined.
/// The kit's face is monospaced, so each letter sits at its index.
fn lit(c: &mut Canvas, v: &View, x: f32, cy: f32, s: &str, hit: u64, a: f32) {
    let (t, k, f) = (v.t, v.k, v.font);
    let adv = text_width(f, 16.0, "M");
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let on = i < 64 && hit >> i & 1 == 1;
        let mut j = i + 1;
        while j < chars.len() && (j < 64 && hit >> j & 1 == 1) == on {
            j += 1;
        }
        let run: String = chars[i..j].iter().collect();
        let col = if on { t.accent } else { t.text };
        let rx = x + i as f32 * adv;
        c.text(f, 16.0 * k, rx * k, cy * k, &run, Rgba::hex(col, a));
        if on {
            let w = (j - i) as f32 * adv;
            c.solid(
                rx * k,
                (cy + 10.0) * k,
                w * k,
                k.round().max(1.0),
                Rgba::hex(t.accent, a * 0.8),
            );
        }
        i = j;
    }
}

/// The selected item, large: what it is, a picture of it, its facts, its text.
fn preview(c: &mut Canvas, v: &View, d: &Detail, it: &Item, foot: f32) {
    let (t, k, f) = (v.t, v.k, v.font);
    let a = v.fade.clamp(0.0, 1.0) * ((v.open - 0.3) / 0.7).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let x0 = LIST + 24.0 + (1.0 - a) * 12.0;
    let w = W - LIST - 48.0;
    let text = |c: &mut Canvas, size: f32, x: f32, cy: f32, s: &str, col: u32, o: f32| {
        c.text(f, size * k, x * k, cy * k, s, Rgba::hex(col, o * a))
    };
    let caps = |c: &mut Canvas, size: f32, x: f32, cy: f32, s: &str, col: u32| {
        c.caps(f, size * k, x * k, cy * k, s, Rgba::hex(col, a))
    };
    let agent = v.agent.map_or(t.accent, |g| g.1);
    let mut y = TOP + 26.0;
    let label = if it.kind == Kind::Agent {
        v.agent.map_or("Agent", |g| g.0)
    } else {
        it.kind.name()
    };
    caps(
        c,
        10.0,
        x0,
        y,
        label,
        if it.kind == Kind::Agent {
            agent
        } else {
            t.accent
        },
    );
    y += 26.0;
    let title = if it.kind == Kind::Calc {
        format!("{} =", it.sub)
    } else if it.kind == Kind::Agent && v.ctx.is_some() {
        format!("About {}", v.ctx.map_or("", |i| i.title.as_str()))
    } else {
        it.title.replace('\n', " ")
    };
    text(c, 19.0, x0, y, &fit(f, 19.0, &title, w), t.text, 1.0);
    y += 26.0;

    // The picture of it.
    let room = (foot - y - 16.0).max(0.0);
    if let Some(th) = v.thumb {
        let (tw, thh) = (th.w as f32 / k, th.h as f32 / k);
        let px = (x0 * k) as usize;
        let py = (y * k) as usize;
        blit_fade(c, px, py, th, a);
        c.ticks(
            (
                (x0 - 4.0) * k,
                (y - 4.0) * k,
                (tw + 8.0) * k,
                (thh + 8.0) * k,
            ),
            8.0 * k,
            k,
            Rgba::hex(t.accent, a),
        );
        y += thh + 20.0;
    } else if !d.map.is_empty() {
        // The workspace as a map: every window in outline, this one lit.
        let mh = 150.0f32.min(room * 0.5);
        let mw = (mh * 16.0 / 9.0).min(w);
        c.ticks(
            (x0 * k, y * k, mw * k, mh * k),
            8.0 * k,
            k,
            Rgba::hex(t.dim, a),
        );
        for (r, me) in &d.map {
            let (rx, ry) = (x0 + 6.0 + r[0] * (mw - 12.0), y + 6.0 + r[1] * (mh - 12.0));
            let (rw, rh) = ((r[2] * (mw - 12.0)).max(4.0), (r[3] * (mh - 12.0)).max(4.0));
            let col = if *me { t.accent } else { t.dim };
            if *me {
                c.solid(
                    rx * k,
                    ry * k,
                    rw * k,
                    rh * k,
                    Rgba::hex(t.accent, 0.22 * a),
                );
            }
            let h = k.round().max(1.0);
            for (sx, sy, sw, sh) in [
                (rx, ry, rw, 0.0),
                (rx, ry + rh, rw, 0.0),
                (rx, ry, 0.0, rh),
                (rx + rw, ry, 0.0, rh),
            ] {
                c.solid(
                    sx * k,
                    sy * k,
                    (sw * k).max(h),
                    (sh * k).max(h),
                    Rgba::hex(col, a),
                );
            }
        }
        y += mh + 20.0;
    } else if !d.swatch.is_empty() {
        // A theme: its colours as one segmented strip.
        let n = d.swatch.len() as f32;
        let sw = ((w - (n - 1.0) * 4.0) / n).min(40.0);
        for (i, col) in d.swatch.iter().enumerate() {
            let sx = x0 + i as f32 * (sw + 4.0);
            c.solid(sx * k, y * k, sw * k, 56.0 * k, Rgba::hex(*col, a));
        }
        y += 76.0;
    } else if !d.keys.is_empty() {
        // A keybind: its keys as caps.
        let mut x = x0;
        for key in &d.keys {
            let kw = caps_width(f, 13.0, key).max(16.0) + 28.0;
            c.solid(x * k, y * k, kw * k, 44.0 * k, Rgba::hex(t.light, a));
            c.ticks(
                (x * k, y * k, kw * k, 44.0 * k),
                6.0 * k,
                k,
                Rgba::hex(t.accent, a),
            );
            caps(c, 13.0, x + 14.0, y + 22.0, key, t.text);
            x += kw + 10.0;
        }
        y += 64.0;
    } else if !d.big.is_empty() {
        text(
            c,
            40.0,
            x0,
            y + 20.0,
            &fit(f, 40.0, &d.big, w),
            t.accent,
            1.0,
        );
        y += 60.0;
    } else if it.kind == Kind::Agent {
        // Your agent, as its scope trace: running once you hand it over.
        let kind = if v.sending { Trace::Run } else { Trace::Think };
        c.trace(
            (x0 * k, y * k, w * k, 56.0 * k),
            kind,
            v.beat,
            2.0 * k,
            Rgba::hex(agent, a),
        );
        y += 76.0;
    }

    // Facts: a caps label, then the value.
    for (l, val) in &d.facts {
        if y + 10.0 > foot - 8.0 {
            return;
        }
        caps(c, 9.5, x0, y, l, t.dim);
        text(
            c,
            13.5,
            x0 + 96.0,
            y,
            &fit(f, 13.5, val, w - 96.0),
            t.fg,
            1.0,
        );
        y += 22.0;
    }
    if !d.facts.is_empty() {
        y += 8.0;
    }
    // Its text: a file's first lines (numbered), a folder, a clip, a question.
    let numbered =
        it.kind == Kind::File && d.alt.is_some() && d.facts.first().is_some_and(|f| f.0 == "Size");
    for (i, l) in d.body.iter().enumerate() {
        if y + 8.0 > foot - 8.0 {
            break;
        }
        let mut x = x0;
        if numbered {
            let n = format!("{:>2}", i + 1);
            text(c, 12.0, x, y, &n, t.dim, 0.5);
            x += 28.0;
        }
        text(c, 12.5, x, y, &fit(f, 12.5, l, w - (x - x0)), t.fg, 0.85);
        y += 18.0;
    }
}

/// Draw a thumb at (x, y) device px, at opacity `a`.
fn blit_fade(c: &mut Canvas, x: usize, y: usize, th: &Thumb, a: f32) {
    if a >= 1.0 {
        return c.blit(x, y, th.w, &th.px);
    }
    for (row, src) in th.px.chunks_exact(th.w * 4).enumerate() {
        for (col, p) in src.as_chunks::<4>().0.iter().enumerate() {
            let rgba = Rgba(
                p[2] as f32 / 255.0,
                p[1] as f32 / 255.0,
                p[0] as f32 / 255.0,
                1.0,
            );
            if x + col < c.w && y + row < c.h {
                c.blend(x + col, y + row, rgba, a);
            }
        }
    }
}

/// Decode a PNG or JPEG and box-filter it to fit `mw` x `mh` device px, on
/// `bg` where it is see-through. None for anything else or anything huge.
pub fn thumb(data: &[u8], mw: usize, mh: usize, bg: u32) -> Option<Thumb> {
    use zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let cur = std::io::Cursor::new(data);
    let (px, w, h) = if data.starts_with(b"\x89PNG") {
        let o = DecoderOptions::default()
            .png_set_strip_to_8bit(true)
            .png_set_add_alpha_channel(true);
        let mut d = zune_png::PngDecoder::new_with_options(cur, o);
        let px = d.decode().ok()?.u8()?;
        let (w, h) = d.dimensions()?;
        (px, w, h)
    } else if data.starts_with(&[0xff, 0xd8]) {
        let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(cur, o);
        let px = d.decode().ok()?;
        let i = d.info()?;
        (px, i.width as usize, i.height as usize)
    } else {
        return None;
    };
    if w == 0 || h == 0 || px.len() < w * h * 4 {
        return None;
    }
    let s = (mw as f32 / w as f32).min(mh as f32 / h as f32).min(1.0);
    let (tw, th) = (
        ((w as f32 * s) as usize).max(1),
        ((h as f32 * s) as usize).max(1),
    );
    let bgc = [bg & 255, bg >> 8 & 255, bg >> 16 & 255];
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        let (y0, y1) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1));
        for x in 0..tw {
            let (x0, x1) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1));
            let mut acc = [0u32; 3];
            // At most 8x8 samples a pixel: a big photo shrinks fast, still smooth.
            let (sy, sx) = ((y1 - y0).div_ceil(8), (x1 - x0).div_ceil(8));
            let mut n = 0;
            for py in (y0..y1).step_by(sy) {
                for qx in (x0..x1).step_by(sx) {
                    let p = &px[(py * w + qx) * 4..][..4];
                    let al = p[3] as u32;
                    // RGBA over the ink, into BGR.
                    for (ch, src) in [2, 1, 0].into_iter().enumerate() {
                        acc[ch] += (p[src] as u32 * al + bgc[ch] * (255 - al)) / 255;
                    }
                    n += 1;
                }
            }
            out.extend([acc[0] / n, acc[1] / n, acc[2] / n, 255].map(|v| v as u8));
        }
    }
    Some(Thumb {
        w: tw,
        h: th,
        px: out,
    })
}
