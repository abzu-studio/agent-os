//! Laying out one conversation item at a width: its text buffers and the
//! square fills under them. Cached per item until it changes.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, Metrics, Style, UnderlineStyle,
    Weight, Wrap,
};
use serde_json::Value;

use crate::chat::{Item, Kind, summary};
use crate::md;
use crate::text::{Fonts, attrs, color, height, italic};
use crate::theme::Theme;

/// Sizes in logical pixels (times the scale `k` when laid out).
pub const BODY: f32 = 15.5;
pub const MONO: f32 = 13.5;
pub const SMALL: f32 = 13.0;
/// A tool call's header row.
pub const ROW: f32 = 30.0;
/// Lines of a tool's output shown before "more".
const CAP: usize = 24;

pub struct Block {
    pub x: f32,
    pub y: f32,
    pub buf: Buffer,
    key: u64,
    /// Link targets by `Attrs::metadata` (1-based).
    pub links: Vec<String>,
    /// A code block's text, and its box's top right corner, for Copy.
    pub copy: Option<(String, f32, f32)>,
}

pub struct Laid {
    pub rev: u64,
    pub w: f32,
    pub blocks: Vec<Block>,
    /// Fills under the text: x, y, w, h, colour, alpha.
    pub rects: Vec<(f32, f32, f32, f32, u32, f32)>,
    pub h: f32,
    /// The clickable header (tool calls, thinking): its height.
    pub head: f32,
    /// Collapsed output: the "N more lines" row's y.
    pub more: Option<f32>,
}

struct L<'a> {
    f: &'a mut Fonts,
    t: &'a Theme,
    k: f32,
    w: f32,
    old: HashMap<u64, Buffer>,
    out: Laid,
}

fn hash(x: &impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

impl L<'_> {
    fn m(&self, size: f32, lh: f32) -> Metrics {
        Metrics::new(size * self.k, (size * lh * self.k).ceil())
    }

    /// A text block at (x, y), reused from the last layout when unchanged.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        spans: &[(&str, Attrs)],
        m: Metrics,
        wrap: Wrap,
        id: u64,
    ) -> f32 {
        let key = hash(&(id, w.to_bits(), m.font_size.to_bits(), self.k.to_bits()));
        let buf = match self.old.remove(&key) {
            Some(b) => b,
            None => {
                let mut b = self.f.layout(spans, m, Some(w), wrap);
                if wrap == Wrap::None {
                    b.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
                    b.shape_until_scroll(&mut self.f.fs, false);
                }
                b
            }
        };
        let h = height(&buf);
        self.out.blocks.push(Block {
            x,
            y,
            buf,
            key,
            links: Vec::new(),
            copy: None,
        });
        h
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32, a: f32) {
        self.out.rects.push((x, y, w, h, c, a));
    }

    /// Markdown at (x, y) in width w; returns the height used.
    fn markdown(&mut self, src: &str, x: f32, y0: f32, w: f32, base: u32) -> f32 {
        let (k, t) = (self.k, self.t);
        let doc = md::parse(src);
        let mut y = y0;
        let n = doc.paras.len();
        for (pi, p) in doc.paras.iter().enumerate() {
            let id = hash(&(p, base));
            let indent = p.indent.saturating_sub(1) as f32 * 22.0 * k
                + if p.indent > 0 { 22.0 * k } else { 0.0 };
            let (px, pw) = (x + indent, (w - indent).max(40.0 * k));
            let gap;
            match p.kind {
                md::Kind::Rule => {
                    self.rect(px, y + 10.0 * k, pw, k.max(1.0), t.fg, 0.25);
                    y += 22.0 * k;
                    continue;
                }
                md::Kind::Code | md::Kind::Table => {
                    let pad = 12.0 * k;
                    let code: String = p.spans.iter().map(|s| s.0.as_str()).collect();
                    let at = attrs(t.text, 0.92, crate::text::MONO);
                    let m = self.m(MONO, 1.5);
                    let wrap = if p.kind == md::Kind::Table {
                        Wrap::None
                    } else {
                        Wrap::WordOrGlyph
                    };
                    let top = if p.kind == md::Kind::Code { 4.0 * k } else { 0.0 };
                    let bh = self.block(px + pad, y + pad + top, pw - 2.0 * pad, &[(&code, at)], m, wrap, id);
                    let h = bh + 2.0 * pad + top;
                    self.out.rects.insert(0, (px, y, pw, h, t.dark, 0.55));
                    if p.kind == md::Kind::Code {
                        let b = self.out.blocks.len() - 1;
                        if !p.marker.is_empty() {
                            let m = self.m(SMALL - 1.5, 1.3);
                            let at = attrs(t.dim, 0.8, 0);
                            self.block(px + pad, y + 6.0 * k, pw / 2.0, &[(&p.marker, at)], m, Wrap::None, id ^ 1);
                            // Room above the code for the language and Copy.
                            self.out.blocks[b].y += 12.0 * k;
                            self.out.rects[0].3 += 12.0 * k;
                            y += 12.0 * k;
                        }
                        let r = self.out.rects[0];
                        self.out.blocks[b].copy = Some((code, r.0 + r.2, r.1));
                    }
                    y += h;
                    gap = 12.0 * k;
                }
                _ => {
                    let (size, weight) = match p.kind {
                        md::Kind::Heading(1) => (22.0, Weight::BOLD),
                        md::Kind::Heading(2) => (19.0, Weight::SEMIBOLD),
                        md::Kind::Heading(_) => (16.5, Weight::SEMIBOLD),
                        _ => (BODY, Weight::NORMAL),
                    };
                    if matches!(p.kind, md::Kind::Heading(_)) && pi > 0 {
                        y += 8.0 * k;
                    }
                    let quote = p.kind == md::Kind::Quote;
                    let m = self.m(size, if size > BODY { 1.35 } else { 1.6 });
                    let base_at = Attrs::new()
                        .color(color(if quote { t.fg } else { base }, if quote { 1.0 } else { 0.95 }))
                        .weight(weight);
                    let spans: Vec<(&str, Attrs)> = p
                        .spans
                        .iter()
                        .map(|(s, st, link)| (s.as_str(), style(base_at.clone(), *st, *link, t, m)))
                        .collect();
                    let qx = if quote { 14.0 * k } else { 0.0 };
                    let h = self.block(px + qx, y, pw - qx, &spans, m, Wrap::WordOrGlyph, id);
                    self.out.blocks.last_mut().unwrap().links = doc.links.clone();
                    if quote {
                        self.rect(px, y + 2.0 * k, 3.0 * k, h - 4.0 * k, t.accent, 0.5);
                    }
                    if !p.marker.is_empty() {
                        let at = attrs(t.accent, 0.9, 0);
                        let mw = self.f.measure(&p.marker, BODY * k, 0);
                        self.block(px - mw - 8.0 * k, y, mw + 2.0, &[(&p.marker, at)], m, Wrap::None, id ^ 2);
                    }
                    y += h;
                    let list = p.indent > 0 && doc.paras.get(pi + 1).is_some_and(|q| q.indent > 0);
                    gap = if list { 4.0 * k } else { 10.0 * k };
                }
            }
            if pi + 1 < n {
                y += gap;
            }
        }
        y - y0
    }

    /// Monospace lines; `diff` colours +/- lines. Returns the height.
    #[allow(clippy::too_many_arguments)]
    fn lines(&mut self, lines: &[&str], x: f32, y: f32, w: f32, diff: bool, col: u32, id: u64) -> f32 {
        let t = self.t;
        let text = lines.join("\n");
        let mut spans = Vec::new();
        let mut at = 0;
        for l in lines {
            let c = match l.chars().next() {
                Some('+') if diff => t.green,
                Some('-') if diff => t.red,
                Some('⋯') if diff => t.dim,
                _ => col,
            };
            let end = (at + l.len() + 1).min(text.len());
            spans.push((&text[at..end], attrs(c, 0.95, crate::text::MONO)));
            at = end;
        }
        if spans.is_empty() {
            return 0.0;
        }
        let m = self.m(MONO, 1.5);
        let pad = 10.0 * self.k;
        let h = self.block(x + pad, y + pad * 0.6, w - 2.0 * pad, &spans, m, Wrap::WordOrGlyph, id);
        let bh = h + pad * 1.2;
        self.out.rects.push((x, y, w, bh, t.dark, 0.5));
        if diff {
            let b = self.out.blocks.last().unwrap();
            let rows: Vec<(f32, f32, u32)> = b
                .buf
                .layout_runs()
                .filter_map(|r| {
                    let c = match lines.get(r.line_i)?.chars().next()? {
                        '+' => t.green,
                        '-' => t.red,
                        _ => return None,
                    };
                    Some((r.line_top, r.line_height, c))
                })
                .collect();
            for (top, lh, c) in rows {
                self.rect(x, y + pad * 0.6 + top, w, lh, c, 0.1);
            }
        }
        bh
    }
}

fn style(a: Attrs<'static>, st: u8, link: u16, t: &Theme, m: Metrics) -> Attrs<'static> {
    let mut a = a;
    if st & md::BOLD != 0 {
        a = a.weight(Weight::SEMIBOLD);
    }
    if st & md::ITALIC != 0 {
        a = a.style(Style::Italic);
    }
    if st & md::CODE != 0 {
        let c = aosglass::mix(t.accent, t.text, 0.45);
        a = a
            .family(Family::Monospace)
            .color(color(c, 1.0))
            .metrics(Metrics::new(m.font_size * 0.9, m.line_height));
    }
    if st & md::STRIKE != 0 {
        a.text_decoration.strikethrough = true;
    }
    if st & md::LINK != 0 {
        a = a
            .color(color(t.accent, 1.0))
            .underline(UnderlineStyle::Single)
            .metadata(link as usize);
    }
    a
}

/// The lines of an edit's diff: the result's patch, or the change itself.
fn diff_lines(name: &str, i: &Value, patch: &[String]) -> Vec<String> {
    if !patch.is_empty() {
        return patch.to_vec();
    }
    let s = |v: &Value, k| v[k].as_str().unwrap_or("").to_owned();
    let pair = |old: &str, new: &str| -> Vec<String> {
        let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let post = a[pre..]
            .iter()
            .rev()
            .zip(b[pre..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let mut out: Vec<String> = a[..pre].iter().map(|l| format!(" {l}")).collect();
        out.extend(a[pre..a.len() - post].iter().map(|l| format!("-{l}")));
        out.extend(b[pre..b.len() - post].iter().map(|l| format!("+{l}")));
        out.extend(a[a.len() - post..].iter().map(|l| format!(" {l}")));
        out
    };
    match name {
        "Write" => s(i, "content").lines().map(|l| format!("+{l}")).collect(),
        "MultiEdit" => {
            let mut out = Vec::new();
            for e in i["edits"].as_array().into_iter().flatten() {
                if !out.is_empty() {
                    out.push("⋯".into());
                }
                out.extend(pair(&s(e, "old_string"), &s(e, "new_string")));
            }
            out
        }
        "NotebookEdit" => s(i, "new_source").lines().map(|l| format!("+{l}")).collect(),
        _ => pair(&s(i, "old_string"), &s(i, "new_string")),
    }
}

/// Lay out `it` in width `w` (pixels) at scale `k`, reusing `old`'s buffers.
pub fn lay(f: &mut Fonts, t: &Theme, it: &Item, w: f32, k: f32, old: Option<Laid>) -> Laid {
    let mut l = L {
        f,
        t,
        k,
        w,
        old: old
            .map(|o| o.blocks.into_iter().map(|b| (b.key, b.buf)).collect())
            .unwrap_or_default(),
        out: Laid {
            rev: it.rev,
            w,
            blocks: Vec::new(),
            rects: Vec::new(),
            h: 0.0,
            head: 0.0,
            more: None,
        },
    };
    let id = hash(&(it.rev, it.open, it.full)) ^ it.kind as u64;
    l.out.h = match it.kind {
        Kind::User => {
            let pad = 14.0 * k;
            let mut txt = it.text.clone();
            if it.images > 0 {
                txt += &format!(
                    "{}[{} image{}]",
                    if txt.is_empty() { "" } else { "\n" },
                    it.images,
                    if it.images > 1 { "s" } else { "" }
                );
            }
            let at = attrs(t.text, 1.0, 0);
            let m = l.m(BODY, 1.6);
            let h = l.block(pad + 3.0 * k, pad * 0.7, w - 2.0 * pad, &[(&txt, at)], m, Wrap::WordOrGlyph, hash(&txt));
            let bh = h + pad * 1.4;
            l.out.rects.push((0.0, 0.0, w, bh, t.light, 0.6));
            l.out.rects.push((0.0, 0.0, 3.0 * k, bh, t.accent, 1.0));
            bh
        }
        Kind::Text => l.markdown(&it.text, 0.0, 0.0, w, t.text),
        // A redacted thought (signature only) leaves nothing to show.
        Kind::Thinking if !it.live && it.text.trim().is_empty() => 0.0,
        Kind::Thinking => {
            let head = ROW * k;
            l.out.head = head;
            let what = if it.live { "Thinking…" } else { "Thought" };
            let m = l.m(SMALL, 1.3);
            let at = italic(attrs(t.dim, 1.0, 0));
            let label = format!("{} {what}", if it.open { "▾" } else { "▸" });
            l.block(0.0, (head - m.line_height) / 2.0, w, &[(&label, at.clone())], m, Wrap::None, hash(&label));
            if it.open {
                let m = l.m(SMALL, 1.55);
                let h = l.block(18.0 * k, head, w - 18.0 * k, &[(it.text.trim(), at)], m, Wrap::WordOrGlyph, id);
                head + h + 6.0 * k
            } else {
                head
            }
        }
        Kind::Tool => tool(&mut l, it, id),
        Kind::Note | Kind::Error | Kind::Done => {
            let (c, a) = match it.kind {
                Kind::Error => (t.red, 1.0),
                Kind::Done => (t.dim, 0.7),
                _ => (t.fg, 0.9),
            };
            let txt = if it.kind == Kind::Done {
                format!("— {}", it.text)
            } else {
                it.text.clone()
            };
            let m = l.m(SMALL, 1.5);
            let how = if it.kind == Kind::Note && txt.contains('\n') {
                crate::text::MONO
            } else {
                0
            };
            l.block(0.0, 0.0, w, &[(&txt, attrs(c, a, how))], m, Wrap::WordOrGlyph, hash(&txt) ^ c as u64)
        }
    };
    l.out
}

fn tool(l: &mut L, it: &Item, id: u64) -> f32 {
    let (k, t, w) = (l.k, l.t, l.w);
    let tl = it.tool.as_ref().unwrap();
    let head = ROW * k;
    l.out.head = head;
    // Status: a square dot (running, done, failed).
    let dot = match (&tl.result, tl.error) {
        (_, true) => t.red,
        (Some(_), _) => t.green,
        _ => t.accent,
    };
    let d = 7.0 * k;
    l.rect(2.0 * k, (head - d) / 2.0, d, d, dot, if tl.result.is_some() { 0.75 } else { 1.0 });
    let m = l.m(BODY - 1.0, 1.3);
    let ty = (head - m.line_height) / 2.0;
    let name = match tl.name.as_str() {
        "Task" | "Agent" => "Agent".to_owned(),
        n => n.strip_prefix("mcp__").map_or(n.to_owned(), |r| r.replacen("__", " · ", 1)),
    };
    let at = Attrs::new().color(color(t.text, 1.0)).weight(Weight::SEMIBOLD);
    let nw = l.f.measure(&name, m.font_size, crate::text::STRONG) + 10.0 * k;
    let x0 = 18.0 * k;
    l.block(x0, ty, nw + 4.0, &[(&name, at)], m, Wrap::None, hash(&name));
    let input = if tl.input.is_null() {
        serde_json::from_str(&tl.partial).unwrap_or(Value::Null)
    } else {
        tl.input.clone()
    };
    let sum = summary(&tl.name, &input);
    let sx = x0 + nw;
    let mut kids = String::new();
    if !tl.kids.is_empty() && !it.open {
        kids = format!("  ·  {} steps", tl.kids.len());
    }
    let arrow = if it.open { "▾" } else { "▸" };
    let sum = format!("{sum}{kids}");
    let sm = l.m(MONO, 1.3);
    let sw = (w - sx - 24.0 * k).max(10.0);
    l.block(sx, (head - sm.line_height) / 2.0, sw, &[(&sum, attrs(t.fg, 0.85, crate::text::MONO))], sm, Wrap::None, hash(&sum));
    l.block(w - 16.0 * k, ty, 16.0 * k, &[(arrow, attrs(t.dim, 0.8, 0))], m, Wrap::None, hash(&arrow));
    if !it.open {
        // A failure shows its first line even when closed.
        if let (true, Some(r)) = (tl.error, &tl.result) {
            let first = r.lines().next().unwrap_or("");
            let m = l.m(SMALL, 1.4);
            let h = l.block(x0, head, w - x0, &[(first, attrs(t.red, 0.95, 0))], m, Wrap::None, hash(&first));
            return head + h + 4.0 * k;
        }
        return head;
    }
    let (bx, bw) = (x0, w - x0);
    let mut y = head + 2.0 * k;
    let gap = 8.0 * k;
    match tl.name.as_str() {
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let lines = diff_lines(&tl.name, &input, &tl.patch);
            let lines: Vec<&str> = lines.iter().map(String::as_str).take(400).collect();
            y += l.lines(&lines, bx, y, bw, true, t.fg, id) + gap;
        }
        "Bash" => {
            let cmd = format!("$ {}", input["command"].as_str().unwrap_or(""));
            y += l.lines(&cmd.lines().collect::<Vec<_>>(), bx, y, bw, false, t.text, id ^ 3) + 2.0 * k;
        }
        "ExitPlanMode" => {
            let plan = input["plan"].as_str().unwrap_or("");
            let pad = 14.0 * k;
            let h = l.markdown(plan, bx + pad, y + pad, bw - 2.0 * pad, t.text);
            l.out.rects.insert(0, (bx, y, bw, h + 2.0 * pad, t.light, 0.45));
            y += h + 2.0 * pad + gap;
        }
        "TodoWrite" => {
            let mut txt = String::new();
            for td in input["todos"].as_array().into_iter().flatten() {
                let mark = match td["status"].as_str() {
                    Some("completed") => "☑",
                    Some("in_progress") => "◐",
                    _ => "☐",
                };
                txt += &format!("{mark}  {}\n", td["content"].as_str().unwrap_or(""));
            }
            let m = l.m(BODY - 1.0, 1.55);
            y += l.block(bx, y, bw, &[(txt.trim_end(), attrs(t.text, 0.9, 0))], m, Wrap::WordOrGlyph, id) + gap;
        }
        "Task" | "Agent" => {
            if !tl.kids.is_empty() {
                let kids: Vec<&str> = tl.kids.iter().map(String::as_str).collect();
                let m = l.m(SMALL, 1.45);
                let txt = kids.join("\n");
                y += l.block(bx, y, bw, &[(&txt, attrs(t.dim, 0.9, crate::text::MONO))], m, Wrap::None, id ^ 5) + gap;
            }
        }
        "AskUserQuestion" => {}
        _ => {
            let pretty = serde_json::to_string_pretty(&input).unwrap_or_default();
            let lines: Vec<&str> = pretty.lines().take(CAP).collect();
            if pretty.len() > 2 {
                y += l.lines(&lines, bx, y, bw, false, t.fg, id ^ 7) + 2.0 * k;
            }
        }
    }
    // The result: errors in red, Task/Agent replies as markdown, the rest mono.
    if let Some(r) = &tl.result {
        let r = r.trim_end();
        if matches!(tl.name.as_str(), "Task" | "Agent") && !tl.error {
            y += l.markdown(r, bx, y, bw, t.fg) + gap;
        } else if !r.is_empty() && !matches!(tl.name.as_str(), "Edit" | "MultiEdit" | "Write" | "TodoWrite" | "ExitPlanMode" | "AskUserQuestion" | "NotebookEdit") || tl.error {
            let all: Vec<&str> = r.lines().collect();
            let cap = if it.full { 2000 } else { CAP };
            let shown = &all[..all.len().min(cap)];
            let col = if tl.error { t.red } else { t.fg };
            y += l.lines(shown, bx, y, bw, false, col, id ^ 9);
            if all.len() > cap {
                let more = format!("{} more lines", all.len() - cap);
                let m = l.m(SMALL, 1.6);
                l.out.more = Some(y);
                y += l.block(bx + 10.0 * k, y, bw, &[(&more, attrs(t.dim, 0.9, 0))], m, Wrap::None, hash(&more));
            }
            y += gap;
        }
    }
    y
}
