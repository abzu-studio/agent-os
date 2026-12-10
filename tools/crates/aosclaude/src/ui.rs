//! Painting, hit testing and text selection, in buffer pixels (`k` =
//! pixels per logical pixel: the output scale times the zoom).
//!
//! Layout, top to bottom: the header (folder, title, model, effort, mode,
//! MCP, sessions), the conversation in a centred reading column, Claude's
//! open question (a permission, a plan, AskUserQuestion), the input, and
//! a status line. No borders: glass, tints and space.

use cosmic_text::{Cursor, Edit, Metrics, Wrap};
use serde_json::Value;

use crate::St;
use crate::chat::{Ask, Kind, Meta, summary};
use crate::draw::{Canvas, Rgba};
use crate::lay::{self, BODY, MONO, SMALL};
use crate::text::{self, MONO as M, STRONG, attrs, height};

pub type Rect = (f32, f32, f32, f32);
/// A place in the conversation's text: item, block, line, byte.
pub type Pt = (usize, usize, usize, usize);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu {
    Model,
    Effort,
    Mode,
    Mcp,
    Sessions,
    Folders,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Toggle(usize),
    More(usize),
    Copy(usize, usize),
    Menu(Menu),
    Pick(usize),
    Comp(usize),
    New,
    Tab(usize),
    Close(usize),
    Coord,
    Allow(usize, bool),
    Deny(usize),
    Plan(usize, Option<&'static str>),
    Opt(usize, usize, usize),
    Submit(usize),
    Stop,
    Send,
    Unimage(usize),
    Input,
}

pub fn in_rect(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.0 && p.1 >= r.1 && p.0 < r.0 + r.2 && p.1 < r.1 + r.3
}

/// The topmost hit under `p` (later ones are drawn on top).
pub fn hit(hits: &[(Rect, Hit)], p: (f32, f32)) -> Option<Hit> {
    hits.iter().rev().find(|(r, _)| in_rect(*r, p)).map(|h| h.1)
}

const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn mode_label(m: &str) -> &'static str {
    match m {
        "acceptEdits" => "Accept edits",
        "plan" => "Plan mode",
        "auto" => "Auto mode",
        "bypassPermissions" => "Bypass permissions",
        "dontAsk" => "Don't ask",
        _ => "Ask before edits",
    }
}

/// The model entry the session runs on.
pub fn model(m: &Meta) -> Option<&crate::chat::Model> {
    m.models
        .iter()
        .find(|x| x.value == m.model)
        .or_else(|| m.models.iter().find(|x| !m.model.is_empty() && x.resolved == m.model))
        .or_else(|| m.models.iter().find(|x| x.value == "default"))
}

/// "claude-opus-5-5" as "Opus 5.5"; a picker entry by its own name.
pub fn model_name(m: &Meta) -> String {
    let id = model(m).map_or(m.model.as_str(), |x| if x.resolved.is_empty() { &x.value } else { &x.resolved });
    let id = if id.starts_with("claude-") { id } else { m.model.as_str() };
    let Some(rest) = id.strip_prefix("claude-") else {
        return match model(m) {
            Some(x) => x.name.trim_end_matches(" (recommended)").to_owned(),
            // Before Claude Code starts: the alias from settings, capitalised.
            None if !m.model.is_empty() => m.model[..1].to_uppercase() + &m.model[1..],
            None => "Model".into(),
        };
    };
    let mut parts = rest.split(['-', '[']).filter(|p| p.len() < 8);
    let family = parts.next().unwrap_or("");
    let ver: Vec<&str> = parts.take_while(|p| p.chars().all(|c| c.is_ascii_digit())).collect();
    let mut f = family.to_owned();
    if let Some(c) = f.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    format!("{f} {}", ver.join(".")).trim().to_owned()
}

pub fn efforts(m: &Meta) -> Vec<String> {
    model(m).map(|x| x.efforts.clone()).unwrap_or_default()
}

/// The effort level set in Claude Code's user settings, if any.
/// A string from the user's Claude Code settings.json.
pub fn setting(key: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    std::fs::read_to_string(format!("{home}/.claude/settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v[key].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// aosclaude's state folder (zoom, coordinators).
pub fn state_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".local/state"))
        .join("aosclaude")
}

fn zoom_file() -> std::path::PathBuf {
    state_dir().join("zoom")
}

pub fn load_zoom() -> f32 {
    std::fs::read_to_string(zoom_file())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .filter(|z: &f32| (0.5..=3.0).contains(z))
        .unwrap_or(1.0)
}

pub fn save_zoom(z: f32) {
    let f = zoom_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(f, format!("{z}\n"));
}

pub fn base64(d: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Every question of an AskUserQuestion has an answer.
pub fn answered(a: &Ask) -> bool {
    a.picks.iter().zip(&a.other).all(|(p, o)| p.contains(&true) || !o.is_empty())
}

/// The suggestion "always allow" applies: one that persists, else the first.
pub fn always(a: &Ask) -> Option<Value> {
    let s = a.suggestions.as_array()?;
    s.iter()
        .find(|x| x["destination"] == "localSettings" && x["type"] == "addRules")
        .or_else(|| s.first())
        .cloned()
}

fn always_label(a: &Ask) -> Option<String> {
    let s = always(a)?;
    Some(match s["type"].as_str()? {
        "addRules" => {
            let rules: Vec<String> = s["rules"]
                .as_array()?
                .iter()
                .map(|r| {
                    let t = r["toolName"].as_str().unwrap_or("");
                    match r["ruleContent"].as_str() {
                        Some(c) if !c.is_empty() => format!("{t}({c})"),
                        _ => t.to_owned(),
                    }
                })
                .collect();
            let mut l = format!("Always allow {}", rules.join(", "));
            if l.chars().count() > 48 {
                l = l.chars().take(46).collect::<String>() + "…";
            }
            l
        }
        "setMode" => "Allow all edits this session".into(),
        "addDirectories" => "Always allow this folder".into(),
        _ => "Always allow".into(),
    })
}

fn tilde(p: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match p.strip_prefix(&home) {
        Some(r) if !home.is_empty() => format!("~{r}"),
        _ => p.to_owned(),
    }
}

/// The conversation position under `p` (clamped into the conversation).
pub fn point(st: &St, p: (f32, f32)) -> Option<Pt> {
    let a = st.area;
    let y = p.1.clamp(a.1, a.1 + a.3 - 1.0) - a.1 + st.scroll;
    let i = st.item_y.iter().rposition(|&iy| iy <= y)?;
    let l = st.laid.get(i)?.as_ref()?;
    let (rx, ry) = (p.0 - a.0, y - st.item_y[i]);
    let bi = l
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.y <= ry)
        .min_by(|(_, x), (_, y)| {
            let d = |b: &lay::Block| (ry - (b.y + height(&b.buf))).max(0.0) + if rx < b.x { 1.0 } else { 0.0 };
            d(x).total_cmp(&d(y))
        })
        .map(|(j, _)| j)
        .or((!l.blocks.is_empty()).then_some(0))?;
    let b = &l.blocks[bi];
    let c = b.buf.hit(rx - b.x, (ry - b.y).max(0.0)).unwrap_or(Cursor::new(0, 0));
    Some((i, bi, c.line, c.index))
}

fn end_of(b: &cosmic_text::Buffer) -> Cursor {
    let n = b.lines.len().saturating_sub(1);
    Cursor::new(n, b.lines.get(n).map_or(0, |l| l.text().len()))
}

fn order(a: Pt, b: Pt) -> (Pt, Pt) {
    if a <= b { (a, b) } else { (b, a) }
}

/// The selection's range within block (i, j), if it touches it.
fn sel_in(sel: Option<(Pt, Pt)>, i: usize, j: usize, b: &cosmic_text::Buffer) -> Option<(Cursor, Cursor)> {
    let (a, z) = order(sel?.0, sel?.1);
    if a == z || (i, j) < (a.0, a.1) || (i, j) > (z.0, z.1) {
        return None;
    }
    let s = if (i, j) == (a.0, a.1) { Cursor::new(a.2, a.3) } else { Cursor::new(0, 0) };
    let e = if (i, j) == (z.0, z.1) { Cursor::new(z.2, z.3) } else { end_of(b) };
    Some((s, e))
}

pub fn selected_text(st: &St, a: Pt, b: Pt) -> String {
    let (a, z) = order(a, b);
    let mut out = String::new();
    for i in a.0..=z.0 {
        let Some(Some(l)) = st.laid.get(i) else { continue };
        for (j, blk) in l.blocks.iter().enumerate() {
            let Some((s, e)) = sel_in(Some((a, z)), i, j, &blk.buf) else { continue };
            if !out.is_empty() {
                out.push('\n');
            }
            for (n, line) in blk.buf.lines.iter().enumerate().take(e.line + 1).skip(s.line) {
                let t = line.text();
                let from = if n == s.line { s.index.min(t.len()) } else { 0 };
                let to = if n == e.line { e.index.min(t.len()) } else { t.len() };
                out += &t[from..to.max(from)];
                if n < e.line {
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// The link under a position, if any.
pub fn link_at(st: &St, p: Pt) -> Option<String> {
    let b = st.laid.get(p.0)?.as_ref()?.blocks.get(p.1)?;
    let run = b.buf.layout_runs().find(|r| r.line_i == p.2)?;
    let g = run.glyphs.iter().find(|g| g.start <= p.3 && p.3 < g.end.max(g.start + 1))?;
    b.links.get(g.metadata.checked_sub(1)?).cloned()
}

impl St {
    /// Paint the whole window into `c`.
    pub fn paint(&mut self, c: &mut Canvas) {
        let (k, t) = (self.k(), self.theme);
        let (w, h) = (c.w as f32, c.h as f32);
        self.hits.clear();
        c.glass(t.bg, 0.96);
        let mut head = 46.0 * k;
        let anchors = self.header(c, head);
        head = self.tab_strip(c, head);

        // Bottom up: status line, input, Claude's question.
        let col = (w - 40.0 * k).min(900.0 * k).max(100.0);
        let cx = ((w - col) / 2.0).round();
        let status_h = 28.0 * k;
        let sy = h - status_h - 4.0 * k;
        self.status(c, cx, sy, col, status_h);
        let iy = self.input_box(c, cx, sy, col);
        let mut top = iy - 10.0 * k;
        if !self.chat.asks.is_empty() {
            top = self.ask_card(c, cx, top, col) - 10.0 * k;
        }

        // The conversation.
        self.area = (cx, head, col, (top - head).max(0.0));
        self.conversation(c);
        self.completions_popup(c, cx, iy, col);
        if let Some(m) = self.menu {
            self.menu_panel(c, m, &anchors);
        }
    }

    fn chip(&mut self, c: &mut Canvas, right: f32, cy: f32, label: &str, col: u32, hit: Hit) -> f32 {
        let k = self.k();
        let size = 13.5 * k;
        let tw = self.fonts.measure(label, size, 0);
        let (bw, bh) = (tw + 22.0 * k, 30.0 * k);
        let r = (right - bw, cy - bh / 2.0, bw, bh);
        let hover = self.hover == Some(hit);
        let open = matches!(hit, Hit::Menu(m) if self.menu == Some(m));
        if hover || open {
            self.glass_button(c, r, (self.theme.text, aosglass::SELECTED), hover);
        }
        let fg = if hover || open { self.theme.text } else { col };
        self.fonts.text(c, label, r.0 + 11.0 * k, cy, size, 0, fg, 1.0);
        self.hits.push((r, hit));
        r.0
    }

    /// The liquid-glass button, square, over `r` (pixels).
    fn glass_button(&self, c: &mut Canvas, r: Rect, tint: (u32, f32), hover: bool) {
        let k = self.k();
        let t = self.theme;
        let mut l = aosglass::button((r.0 / k, r.1 / k, r.2 / k, r.3 / k), hover as u8 as f32, 0.0, tint);
        if tint.0 == t.accent {
            (l.tint.0, l.tint_to) = (t.deep, t.accent);
        }
        aosglass::lens(c.buf, c.w, c.h, k, &l, t.bg);
    }

    /// A text button; `primary` fills it with the accent gradient.
    fn button(&mut self, c: &mut Canvas, x: f32, cy: f32, label: &str, primary: bool, hit: Hit) -> f32 {
        let k = self.k();
        let t = self.theme;
        let size = 13.5 * k;
        let tw = self.fonts.measure(label, size, STRONG);
        let r = (x, cy - 16.0 * k, tw + 28.0 * k, 32.0 * k);
        let hover = self.hover == Some(hit);
        if primary {
            self.glass_button(c, r, (t.accent, 0.9), hover);
        } else {
            self.glass_button(c, r, (t.text, if hover { aosglass::SELECTED } else { 0.05 }), hover);
        }
        let fg = if primary { 0xffffff } else { t.text };
        self.fonts.text(c, label, r.0 + 14.0 * k, cy, size, STRONG, fg, 1.0);
        self.hits.push((r, hit));
        r.0 + r.2
    }

    fn header(&mut self, c: &mut Canvas, hh: f32) -> Vec<(Menu, Rect)> {
        let (k, t) = (self.k(), self.theme);
        let cy = hh / 2.0 + 2.0 * k;
        let w = c.w as f32;
        let mut anchors = Vec::new();
        let mut x = w - 12.0 * k;
        let mut chip = |st: &mut St, c: &mut Canvas, label: String, col: u32, hit: Hit, x: &mut f32| {
            let r0 = *x;
            *x = st.chip(c, *x, cy, &label, col, hit) - 2.0 * k;
            if let Hit::Menu(m) = hit {
                anchors.push((m, (*x, cy + 18.0 * k, r0 - *x, 0.0)));
            }
        };
        chip(self, c, "Sessions".into(), t.fg, Hit::Menu(Menu::Sessions), &mut x);
        let m = &self.chat.meta;
        if !m.mcp.is_empty() {
            let bad = m.mcp.iter().any(|s| s.1 == "failed" || s.1 == "needs-auth");
            let ok = m.mcp.iter().filter(|s| s.1 == "connected").count();
            let label = format!("MCP {ok}/{}", m.mcp.len());
            chip(self, c, label, if bad { t.red } else { t.fg }, Hit::Menu(Menu::Mcp), &mut x);
        }
        let mode = self.chat.meta.mode.clone();
        let mcol = match mode.as_str() {
            "plan" => t.yellow,
            "acceptEdits" => t.green,
            "auto" | "bypassPermissions" => t.accent,
            _ => t.fg,
        };
        chip(self, c, mode_label(&mode).into(), mcol, Hit::Menu(Menu::Mode), &mut x);
        if !efforts(&self.chat.meta).is_empty() {
            let e = &self.chat.meta.effort;
            let label = format!("Effort {}", if e.is_empty() { "auto" } else { e });
            chip(self, c, label, t.fg, Hit::Menu(Menu::Effort), &mut x);
        }
        let name = model_name(&self.chat.meta);
        chip(self, c, name, t.accent, Hit::Menu(Menu::Model), &mut x);

        // Left: the project (click to switch); the tabs below name the threads.
        let folder = self.cwd.rsplit('/').find(|s| !s.is_empty()).unwrap_or("/").to_owned();
        let fx = 16.0 * k;
        let size = 15.0 * k;
        let fw = self.fonts.measure(&folder, size, STRONG);
        let r = (fx - 8.0 * k, cy - 15.0 * k, fw + 16.0 * k, 30.0 * k);
        let hover = self.hover == Some(Hit::Menu(Menu::Folders));
        if hover || self.menu == Some(Menu::Folders) {
            self.glass_button(c, r, (t.text, aosglass::SELECTED), hover);
        }
        self.fonts.text(c, &folder, fx, cy, size, STRONG, t.text, 1.0);
        self.hits.push((r, Hit::Menu(Menu::Folders)));
        anchors.push((Menu::Folders, (r.0, cy + 18.0 * k, r.2, 0.0)));
        anchors
    }

    /// The project's threads as tabs, coordinator first; returns its bottom.
    fn tab_strip(&mut self, c: &mut Canvas, y: f32) -> f32 {
        let (k, t) = (self.k(), self.theme);
        let h = 34.0 * k;
        let cy = y + h / 2.0;
        let size = 13.5 * k;
        let mut x = 10.0 * k;
        let tabs = self.project_tabs();
        let wide = (c.w as f32 - 120.0 * k) / (tabs.len() as f32 + 1.0);
        let maxw = wide.clamp(90.0 * k, 240.0 * k);
        if !tabs.iter().any(|&i| self.tabs[i].coord) {
            let r = (x, y + 2.0 * k, self.fonts.measure("◆ Coordinator", size, 0) + 24.0 * k, h - 4.0 * k);
            let hover = self.hover == Some(Hit::Coord);
            if hover {
                self.glass_button(c, r, (t.text, aosglass::SELECTED), true);
            }
            self.fonts.text(c, "◆ Coordinator", r.0 + 12.0 * k, cy, size, 0, if hover { t.text } else { t.dim }, 1.0);
            self.hits.push((r, Hit::Coord));
            x += r.2 + 2.0 * k;
        }
        for i in tabs {
            let tab = &self.tabs[i];
            let ch = self.tab_chat(i);
            let (dot, dc) = if !ch.asks.is_empty() {
                ("● ", t.yellow)
            } else if ch.busy {
                ("● ", t.accent)
            } else if tab.unread {
                ("● ", t.fg)
            } else {
                ("", t.fg)
            };
            let name = if tab.coord { "◆ Coordinator".to_owned() } else { crate::tabs::title(ch).to_owned() };
            let active = i == self.cur;
            let hover = self.hover == Some(Hit::Tab(i)) || self.hover == Some(Hit::Close(i));
            let dw = if dot.is_empty() { 0.0 } else { self.fonts.measure(dot, size, 0) };
            let close = 22.0 * k;
            let tw = (self.fonts.measure(&name, size, 0) + dw).min(maxw);
            let r = (x, y + 2.0 * k, tw + 24.0 * k + close, h - 4.0 * k);
            if active || hover {
                self.glass_button(c, r, (t.text, if active { aosglass::SELECTED } else { 0.05 }), hover);
            }
            if active {
                c.rect(r.0, r.1 + r.3 - 2.0 * k, r.2, 2.0 * k, Rgba::hex(t.accent, 1.0));
            }
            let mut tx = r.0 + 12.0 * k;
            if dw > 0.0 {
                self.fonts.text(c, dot, tx, cy, size, 0, dc, 1.0);
                tx += dw;
            }
            let m = Metrics::new(size, (size * 1.3).ceil());
            let fg = if active { t.text } else { t.dim };
            let mut b = self.fonts.layout(&[(&name, attrs(fg, 1.0, 0))], m, Some(tw - dw + 1.0), Wrap::None);
            b.set_ellipsize(cosmic_text::Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1)));
            b.shape_until_scroll(&mut self.fonts.fs, false);
            self.fonts.draw(c, &mut b, tx, cy - m.line_height / 2.0);
            self.hits.push((r, Hit::Tab(i)));
            if active || hover {
                let cr = (r.0 + r.2 - close - 4.0 * k, r.1, close, r.3);
                let ch = self.hover == Some(Hit::Close(i));
                self.fonts.text(c, "×", cr.0 + 5.0 * k, cy, size + 2.0 * k, 0, if ch { t.red } else { t.dim }, 1.0);
                self.hits.push((cr, Hit::Close(i)));
            }
            x += r.2 + 2.0 * k;
        }
        let r = (x, y + 2.0 * k, 30.0 * k, h - 4.0 * k);
        let hover = self.hover == Some(Hit::New);
        if hover {
            self.glass_button(c, r, (t.text, aosglass::SELECTED), true);
        }
        self.fonts.text(c, "+", r.0 + 10.0 * k, cy, size + 3.0 * k, 0, if hover { t.text } else { t.dim }, 1.0);
        self.hits.push((r, Hit::New));
        y + h
    }

    fn status(&mut self, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
        let (k, t) = (self.k(), self.theme);
        let cy = y + h / 2.0;
        let size = 12.5 * k;
        let m = &self.chat.meta;
        let left = if self.chat.busy {
            let what = if m.status.is_empty() { "Working".to_owned() } else {
                let mut s = m.status.clone();
                if let Some(f) = s.get_mut(..1) { f.make_ascii_uppercase(); }
                s
            };
            format!("{} {what}…  ·  esc to interrupt", SPIN[self.spin % SPIN.len()])
        } else {
            format!("{}  ·  shift+tab to switch", mode_label(&m.mode))
        };
        let col = if self.chat.busy { t.accent } else { t.dim };
        self.fonts.text(c, &left, x + 4.0 * k, cy, size, 0, col, 1.0);
        let win = if m.window > 0 { m.window } else { 200_000 };
        let mut right = Vec::new();
        if m.context > 0 {
            right.push(format!("context {}%", (m.context * 100 / win).min(100)));
        }
        if m.cost > 0.0 {
            right.push(format!("${:.2}", m.cost));
        }
        if !m.version.is_empty() {
            right.push(format!("Claude Code {}", m.version));
        }
        let r = right.join("  ·  ");
        let rw = self.fonts.measure(&r, size, 0);
        self.fonts.text(c, &r, x + w - rw - 4.0 * k, cy, size, 0, t.dim, 0.8);
    }

    /// The input box above `bottom`; returns its top.
    fn input_box(&mut self, c: &mut Canvas, x: f32, bottom: f32, w: f32) -> f32 {
        let (k, t) = (self.k(), self.theme);
        let pad = 14.0 * k;
        let m = Metrics::new(BODY * k, (BODY * 1.5 * k).ceil());
        let busy_empty = self.chat.busy && self.text().is_empty() && self.images.is_empty();
        let label = if busy_empty { "Stop" } else { "Send" };
        let bw = self.fonts.measure(label, 13.5 * k, STRONG) + 28.0 * k;
        let ew = (w - 2.0 * pad - bw - 12.0 * k).max(40.0);
        // Shape at full height to count the wrapped lines, then show up to 10.
        let fs = &mut self.fonts.fs;
        let lines = self.editor.with_buffer_mut(|b| {
            b.set_metrics_and_size(m, Some(ew), None);
            b.shape_until_scroll(fs, false);
            b.lines.iter().map(|l| l.layout_opt().map_or(1, |v| v.len().max(1))).sum::<usize>()
        });
        let shown = lines.clamp(1, 10) as f32;
        let eh = shown * m.line_height;
        self.editor.with_buffer_mut(|b| b.set_size(Some(ew), Some(eh)));
        self.editor.shape_as_needed(fs, true);
        let ih = eh + 2.0 * pad;
        let mut y = bottom - ih;
        let r = (x, y, w, ih);
        c.rect(r.0, r.1, r.2, r.3, Rgba::hex(t.light, 0.7));
        c.grad(r.0, r.1, 3.0 * k, r.3, (Rgba::hex(t.accent, 1.0), Rgba::hex(t.deep, 1.0)), true);
        self.input = (x + pad, y + pad, ew, eh);
        self.hits.push(((x, y, w - bw - pad, ih), Hit::Input));
        let empty = self.text().is_empty();
        if empty {
            let hint = if !self.chat.asks.is_empty() {
                "Type to tell Claude what to do instead"
            } else {
                "Message Claude   ·   / for commands   ·   shift+enter for a new line"
            };
            self.fonts.text(c, hint, x + pad, y + pad + m.line_height / 2.0, BODY * k, 0, t.dim, 0.75);
        }
        let (ox, oy) = (self.input.0.round() as i32, self.input.1.round() as i32);
        let clip = c.clip;
        c.clip_to(self.input);
        let fs = &mut self.fonts.fs;
        let cache = &mut self.fonts.cache;
        let cursor = if self.focused || empty { text::color(t.accent, 1.0) } else { text::color(t.accent, 0.0) };
        self.editor.draw(
            fs,
            cache,
            text::color(t.text, 1.0),
            cursor,
            text::color(t.accent, 0.35),
            text::color(0xffffff, 1.0),
            |gx, gy, gw, gh, col| {
                let rgba = Rgba(col.r() as f32 / 255.0, col.g() as f32 / 255.0, col.b() as f32 / 255.0, 1.0);
                let a = col.a() as f32 / 255.0;
                for yy in 0..gh as i32 {
                    for xx in 0..gw as i32 {
                        c.blend(ox + gx + xx, oy + gy + yy, rgba, a);
                    }
                }
            },
        );
        c.clip = clip;
        let hit = if busy_empty { Hit::Stop } else { Hit::Send };
        let by = y + ih - pad - 16.0 * k + (m.line_height - 32.0 * k) / 2.0 + 16.0 * k - m.line_height / 2.0;
        let by = by.min(y + ih / 2.0).max(y + 16.0 * k + 2.0);
        self.button(c, x + w - bw - pad + 4.0 * k, by.max(y + ih - pad - m.line_height / 2.0), label, !busy_empty, hit);
        // Pasted images wait above the box.
        if !self.images.is_empty() {
            y -= 34.0 * k;
            let mut ix = x;
            for i in 0..self.images.len() {
                let label = format!("Image {}  ×", i + 1);
                let lw = self.fonts.measure(&label, 13.0 * k, 0) + 20.0 * k;
                let r = (ix, y, lw, 28.0 * k);
                c.rect(r.0, r.1, r.2, r.3, Rgba::hex(t.light, 0.8));
                self.fonts.text(c, &label, ix + 10.0 * k, y + 14.0 * k, 13.0 * k, 0, t.text, 1.0);
                self.hits.push((r, Hit::Unimage(i)));
                ix += lw + 6.0 * k;
            }
        }
        y
    }

    fn completions_popup(&mut self, c: &mut Canvas, x: f32, iy: f32, w: f32) {
        let comp = self.completions();
        if comp.is_empty() {
            return;
        }
        let (k, t) = (self.k(), self.theme);
        let rh = 32.0 * k;
        let h = rh * comp.len() as f32 + 8.0 * k;
        let y = iy - h - 6.0 * k;
        c.glow(x, y, w, h, 18.0 * k, Rgba(0.0, 0.0, 0.0, 0.35));
        c.rect(x, y, w, h, Rgba::hex(t.dark, 0.97));
        let sel = self.comp_sel.min(comp.len() - 1);
        for (i, (name, desc)) in comp.iter().enumerate() {
            let ry = y + 4.0 * k + i as f32 * rh;
            let hit = Hit::Comp(i);
            if i == sel || self.hover == Some(hit) {
                c.rect(x, ry, w, rh, Rgba::hex(t.accent, if i == sel { 0.22 } else { 0.1 }));
            }
            let nw = self.fonts.text(c, &format!("/{name}"), x + 14.0 * k, ry + rh / 2.0, MONO * k, M, t.text, 1.0);
            let dx = x + 14.0 * k + nw.max(150.0 * k) + 16.0 * k;
            let room = x + w - dx - 12.0 * k;
            if room > 30.0 * k {
                let m = Metrics::new(13.0 * k, (13.0 * 1.3 * k).ceil());
                let mut b = self.fonts.layout(&[(desc.as_str(), attrs(t.dim, 1.0, 0))], m, Some(room), Wrap::None);
                b.set_ellipsize(cosmic_text::Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1)));
                b.shape_until_scroll(&mut self.fonts.fs, false);
                self.fonts.draw(c, &mut b, dx, ry + (rh - m.line_height) / 2.0);
            }
            self.hits.push(((x, ry, w, rh), hit));
        }
    }

    /// Claude's open question above `bottom`; returns its top.
    fn ask_card(&mut self, c: &mut Canvas, x: f32, bottom: f32, w: f32) -> f32 {
        let (k, t) = (self.k(), self.theme);
        let pad = 16.0 * k;
        let a = &self.chat.asks[0];
        let more = self.chat.asks.len() - 1;
        let iw = w - 2.0 * pad - 3.0 * k;
        // Lay out the card's text first, to know its height.
        let mut parts: Vec<(cosmic_text::Buffer, f32, Option<Hit>)> = Vec::new();
        let buf = |st: &mut St, s: &str, size: f32, how: u8, col: u32, a: f32, indent: f32, hit: Option<Hit>, parts: &mut Vec<_>| {
            let m = Metrics::new(size * k, (size * 1.45 * k).ceil());
            let mut at = attrs(col, a, how);
            if how & STRONG != 0 {
                at = at.weight(cosmic_text::Weight::SEMIBOLD);
            }
            let b = st.fonts.layout(&[(s, at)], m, Some(iw - indent), Wrap::WordOrGlyph);
            parts.push((b, indent, hit));
        };
        let tool = a.tool.clone();
        let input = a.input.clone();
        let reason = a.reason.clone();
        let picks = a.picks.clone();
        let other = a.other.clone();
        let label = always_label(a);
        let mut buttons: Vec<(String, bool, Hit)> = Vec::new();
        let hint = match tool.as_str() {
            "AskUserQuestion" => {
                for (q, qv) in input["questions"].as_array().into_iter().flatten().enumerate() {
                    let head = qv["header"].as_str().unwrap_or("").to_uppercase();
                    if !head.is_empty() {
                        buf(self, &head, 11.5, STRONG, t.accent, 1.0, 0.0, None, &mut parts);
                    }
                    buf(self, qv["question"].as_str().unwrap_or(""), BODY, STRONG, t.text, 1.0, 0.0, None, &mut parts);
                    let multi = qv["multiSelect"].as_bool() == Some(true);
                    for (o, ov) in qv["options"].as_array().into_iter().flatten().enumerate() {
                        let on = picks[q].get(o) == Some(&true);
                        let mark = match (multi, on) {
                            (true, true) => "☑",
                            (true, false) => "☐",
                            (false, true) => "●",
                            (false, false) => "○",
                        };
                        let mut s = format!("{mark}  {}", ov["label"].as_str().unwrap_or(""));
                        if let Some(d) = ov["description"].as_str().filter(|d| !d.is_empty()) {
                            s += &format!("  —  {d}");
                        }
                        buf(self, &s, BODY - 0.5, 0, if on { t.text } else { t.fg }, 1.0, 10.0 * k, Some(Hit::Opt(0, q, o)), &mut parts);
                    }
                    if !other[q].is_empty() {
                        buf(self, &format!("›  {}", other[q]), BODY - 0.5, 0, t.accent, 1.0, 10.0 * k, None, &mut parts);
                    }
                }
                let ready = picks.iter().zip(&other).all(|(p, o)| p.contains(&true) || !o.is_empty());
                if picks.len() > 1 || input["questions"][0]["multiSelect"].as_bool() == Some(true) {
                    buttons.push(("Submit".into(), ready, Hit::Submit(0)));
                }
                "pick an option, or type your own answer and press enter"
            }
            "ExitPlanMode" => {
                buf(self, "Ready to code?", BODY + 1.0, STRONG, t.text, 1.0, 0.0, None, &mut parts);
                buf(self, "Claude's plan is above.", SMALL, 0, t.dim, 1.0, 0.0, None, &mut parts);
                buttons.push(("Yes, auto-accept edits".into(), true, Hit::Plan(0, Some("acceptEdits"))));
                buttons.push(("Yes, ask before edits".into(), false, Hit::Plan(0, Some("default"))));
                buttons.push(("Keep planning".into(), false, Hit::Plan(0, None)));
                "ctrl+enter accepts  ·  type feedback and press enter to keep planning"
            }
            _ => {
                let sum = summary(&tool, &input);
                let title = match tool.as_str() {
                    "Bash" => "Run this command?".to_owned(),
                    "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                        let f = sum.rsplit('/').next().unwrap_or(&sum).to_owned();
                        format!("{} {f}?", if tool == "Write" { "Write" } else { "Edit" })
                    }
                    "WebFetch" => "Fetch this page?".into(),
                    "WebSearch" => "Search the web?".into(),
                    n => format!("Allow {}?", n.strip_prefix("mcp__").map_or(n.to_owned(), |r| r.replacen("__", " · ", 1))),
                };
                buf(self, &title, BODY + 1.0, STRONG, t.text, 1.0, 0.0, None, &mut parts);
                let detail = if tool == "Bash" {
                    input["command"].as_str().unwrap_or("").lines().take(8).collect::<Vec<_>>().join("\n")
                } else {
                    sum
                };
                if !detail.is_empty() {
                    buf(self, &detail, MONO, M, t.fg, 1.0, 0.0, None, &mut parts);
                }
                if let Some(d) = input["description"].as_str().filter(|d| !d.is_empty()) {
                    buf(self, d, SMALL, 0, t.dim, 1.0, 0.0, None, &mut parts);
                }
                if !reason.is_empty() {
                    buf(self, &reason, SMALL, 0, t.dim, 1.0, 0.0, None, &mut parts);
                }
                buttons.push(("Allow".into(), true, Hit::Allow(0, false)));
                if let Some(l) = label {
                    buttons.push((l, false, Hit::Allow(0, true)));
                }
                buttons.push(("No".into(), false, Hit::Deny(0)));
                "ctrl+enter allows  ·  esc says no  ·  or type what Claude should do instead"
            }
        };
        let gap = 6.0 * k;
        let body: f32 = parts.iter().map(|p| height(&p.0) + gap).sum();
        let bh = if buttons.is_empty() { 0.0 } else { 44.0 * k };
        let mut ch = pad + body + bh + 22.0 * k + pad * 0.5;
        let max = (c.h as f32 * 0.6).max(160.0 * k);
        ch = ch.min(max);
        let y = bottom - ch;
        c.glow(x, y, w, ch, 22.0 * k, Rgba(0.0, 0.0, 0.0, 0.3));
        c.rect(x, y, w, ch, Rgba::hex(t.light, 0.92));
        c.grad(x, y, 3.0 * k, ch, (Rgba::hex(t.accent, 1.0), Rgba::hex(t.deep, 1.0)), true);
        let clip = c.clip;
        c.clip_to((x, y, w, ch));
        let mut py = y + pad;
        let tx = x + pad + 3.0 * k;
        for (mut b, indent, hit) in parts {
            let bh = height(&b);
            if let Some(hit) = hit {
                let r = (tx, py - 2.0 * k, iw, bh + 4.0 * k);
                if self.hover == Some(hit) {
                    c.rect(r.0, r.1, r.2, r.3, Rgba::hex(t.text, aosglass::HOVER));
                }
                self.hits.push((r, hit));
            }
            self.fonts.draw(c, &mut b, tx + indent, py);
            py += bh + gap;
        }
        let by = (y + ch - pad * 0.5 - 22.0 * k - 20.0 * k).max(py + 16.0 * k);
        let mut bx = tx;
        for (l, primary, hit) in buttons {
            bx = self.button(c, bx, by, &l, primary, hit) + 8.0 * k;
        }
        let hy = y + ch - pad * 0.5 - 11.0 * k;
        let mut h = hint.to_owned();
        if more > 0 {
            h += &format!("  ·  {more} more waiting");
        }
        self.fonts.text(c, &h, tx, hy, 12.0 * k, 0, t.dim, 0.85);
        c.clip = clip;
        y
    }

    fn conversation(&mut self, c: &mut Canvas) {
        let (k, t) = (self.k(), self.theme);
        let (ax, ay, aw, ah) = self.area;
        // Lay out what changed, then place every item.
        let n = self.chat.items.len();
        self.laid.resize_with(n, || None);
        self.item_y.clear();
        let mut y = 18.0 * k;
        for i in 0..n {
            let it = &self.chat.items[i];
            let stale = self.laid[i].as_ref().is_none_or(|l| l.rev != it.rev || l.w != aw);
            if stale {
                let old = self.laid[i].take();
                self.laid[i] = Some(lay::lay(&mut self.fonts, &self.theme, it, aw, k, old));
            }
            // Tool calls sit close together; everything else breathes.
            let tight = it.kind == Kind::Tool && i > 0 && self.chat.items[i - 1].kind == Kind::Tool;
            if i > 0 && self.laid[i].as_ref().is_some_and(|l| l.h > 0.0) {
                y += if tight { 2.0 * k } else if it.kind == Kind::Done { 6.0 * k } else { 16.0 * k };
            }
            self.item_y.push(y);
            y += self.laid[i].as_ref().map_or(0.0, |l| l.h);
        }
        if n == 0 {
            self.empty_state(c);
        }
        self.total = y + 24.0 * k;
        let max = (self.total - ah).max(0.0);
        if self.follow {
            self.scroll_to = max;
            if (self.scroll - max).abs() > ah {
                self.scroll = max - ah * 0.5;
            }
        }
        self.scroll_to = self.scroll_to.clamp(0.0, max);
        self.scroll = self.scroll.clamp(0.0, max.max(self.scroll_to));
        c.clip_to(self.area);
        let sel = self.sel;
        for i in 0..n {
            let top = ay + self.item_y[i] - self.scroll;
            let Some(l) = self.laid[i].as_mut() else { continue };
            if top > ay + ah || top + l.h < ay {
                continue;
            }
            for &(rx, ry, rw, rh, col, a) in &l.rects {
                c.rect(ax + rx, top + ry, rw, rh, Rgba::hex(col, a));
            }
            if l.head > 0.0 {
                let r = (ax, top, aw, l.head);
                let hit = Hit::Toggle(i);
                if self.hover == Some(hit) {
                    c.rect(r.0 - 6.0 * k, r.1, r.2 + 12.0 * k, r.3, Rgba::hex(t.text, aosglass::HOVER));
                }
                self.hits.push((r, hit));
            }
            if let Some(my) = l.more {
                self.hits.push(((ax, top + my, aw, 26.0 * k), Hit::More(i)));
            }
            for (j, b) in l.blocks.iter_mut().enumerate() {
                let (bx, by) = (ax + b.x, top + b.y);
                if let Some((s, e)) = sel_in(sel, i, j, &b.buf) {
                    for run in b.buf.layout_runs() {
                        for (hx, hw) in run.highlight(s, e) {
                            c.rect(bx + hx, by + run.line_top, hw.max(4.0 * k), run.line_height, Rgba::hex(t.accent, 0.32));
                        }
                    }
                }
                self.fonts.draw(c, &mut b.buf, bx, by);
                if let Some((_, right, ctop)) = &b.copy {
                    let hit = Hit::Copy(i, j);
                    let size = 12.0 * k;
                    let lw = self.fonts.measure("Copy", size, 0);
                    let r = (ax + right - lw - 20.0 * k, top + ctop + 2.0 * k, lw + 16.0 * k, 22.0 * k);
                    let a = if self.hover == Some(hit) { 1.0 } else { 0.55 };
                    self.fonts.text(c, "Copy", r.0 + 8.0 * k, r.1 + r.3 / 2.0, size, 0, t.fg, a);
                    self.hits.push((r, hit));
                }
            }
        }
        c.full();
        // A thin scroll indicator when there is more than fits.
        if self.total > ah && ah > 0.0 {
            let bar = (ah * ah / self.total).max(24.0 * k);
            let by = ay + (ah - bar) * (self.scroll / max.max(1.0));
            c.rect(c.w as f32 - 5.0 * k, by, 3.0 * k, bar, Rgba::hex(t.fg, 0.25));
        }
    }

    fn empty_state(&mut self, c: &mut Canvas) {
        let (k, t) = (self.k(), self.theme);
        let (ax, ay, aw, ah) = self.area;
        let cy = ay + ah * 0.42;
        let title = "What should we build?";
        let size = 26.0 * k;
        let tw = self.fonts.measure(title, size, STRONG);
        self.fonts.text(c, title, ax + (aw - tw) / 2.0, cy, size, STRONG, t.text, 1.0);
        let sub = format!("Claude Code in {}", tilde(&self.cwd));
        let sw = self.fonts.measure(&sub, 14.0 * k, 0);
        self.fonts.text(c, &sub, ax + (aw - sw) / 2.0, cy + 34.0 * k, 14.0 * k, 0, t.dim, 1.0);
        let keys = "ctrl+o sessions   ·   ctrl+n new   ·   shift+tab mode   ·   ctrl+= zoom";
        let kw = self.fonts.measure(keys, 12.5 * k, 0);
        self.fonts.text(c, keys, ax + (aw - kw) / 2.0, cy + 62.0 * k, 12.5 * k, 0, t.dim, 0.7);
    }

    fn menu_panel(&mut self, c: &mut Canvas, m: Menu, anchors: &[(Menu, Rect)]) {
        let (k, t) = (self.k(), self.theme);
        let w = c.w as f32;
        let meta = &self.chat.meta;
        // Rows: label, detail, current.
        let rows: Vec<(String, String, bool, u32)> = match m {
            Menu::Model => meta
                .models
                .iter()
                .map(|x| {
                    let cur = model(meta).is_some_and(|c| c.value == x.value);
                    (x.name.clone(), x.desc.clone(), cur, t.text)
                })
                .collect(),
            Menu::Effort => efforts(meta)
                .into_iter()
                .map(|e| {
                    let cur = e == meta.effort;
                    (e, String::new(), cur, t.text)
                })
                .collect(),
            Menu::Mode => self
                .modes()
                .into_iter()
                .map(|(v, l)| (l.to_owned(), String::new(), v == meta.mode, t.text))
                .collect(),
            Menu::Mcp => meta
                .mcp
                .iter()
                .map(|(n, s)| {
                    let (col, what) = match s.as_str() {
                        "connected" => (t.green, "connected · click to turn off"),
                        "disabled" => (t.dim, "off · click to turn on"),
                        "needs-auth" => (t.yellow, "needs sign-in · click to retry"),
                        "pending" => (t.dim, "connecting…"),
                        _ => (t.red, "failed · click to reconnect"),
                    };
                    (n.clone(), what.to_owned(), false, col)
                })
                .collect(),
            Menu::Sessions => {
                let mut v = vec![
                    ("New session".to_owned(), "ctrl+n".to_owned(), false, t.accent),
                    ("Open another folder…".to_owned(), String::new(), false, t.text),
                ];
                v.extend(self.sessions.iter().map(|s| {
                    let cur = s.id == meta.session;
                    (s.title.clone(), crate::sessions::ago(s.when), cur, t.text)
                }));
                v
            }
            Menu::Folders => self.folders.iter().map(|f| (tilde(f), String::new(), *f == self.cwd, t.text)).collect(),
        };
        if rows.is_empty() {
            return;
        }
        let wide = matches!(m, Menu::Sessions | Menu::Folders | Menu::Model | Menu::Mcp);
        let pw = if wide { (560.0 * k).min(w - 24.0 * k) } else { 240.0 * k };
        let rh = if wide { 40.0 * k } else { 34.0 * k };
        let a = anchors.iter().find(|a| a.0 == m).map_or((w - pw - 12.0 * k, 50.0 * k, pw, 0.0), |a| a.1);
        let px = if m == Menu::Folders { a.0 } else { (a.0 + a.2 - pw).max(12.0 * k) };
        let py = a.1 + 4.0 * k;
        let fit = ((c.h as f32 - py - 16.0 * k) / rh).floor().max(1.0) as usize;
        let first = self.menu_sel.saturating_sub(fit.saturating_sub(1));
        let n = rows.len().min(fit);
        let ph = n as f32 * rh + 8.0 * k;
        c.glow(px, py, pw, ph, 24.0 * k, Rgba(0.0, 0.0, 0.0, 0.4));
        c.rect(px, py, pw, ph, Rgba::hex(t.dark, 0.97));
        for (row, (label, detail, cur, col)) in rows.iter().enumerate().skip(first).take(n) {
            let ry = py + 4.0 * k + (row - first) as f32 * rh;
            let hit = Hit::Pick(row);
            if row == self.menu_sel || self.hover == Some(hit) {
                c.rect(px, ry, pw, rh, Rgba::hex(t.accent, if row == self.menu_sel { 0.2 } else { 0.1 }));
            }
            if *cur {
                c.grad(px, ry + 6.0 * k, 3.0 * k, rh - 12.0 * k, (Rgba::hex(t.accent, 1.0), Rgba::hex(t.deep, 1.0)), true);
            }
            let size = 14.0 * k;
            let dw = if detail.is_empty() { 0.0 } else { self.fonts.measure(detail, 12.5 * k, 0).min(pw * 0.45) };
            let room = pw - 32.0 * k - dw - if dw > 0.0 { 16.0 * k } else { 0.0 };
            let lm = Metrics::new(size, (size * 1.3).ceil());
            let at = if *cur { attrs(*col, 1.0, STRONG).weight(cosmic_text::Weight::SEMIBOLD) } else { attrs(*col, 1.0, 0) };
            let mut b = self.fonts.layout(&[(label.as_str(), at)], lm, Some(room.max(20.0)), Wrap::None);
            b.set_ellipsize(cosmic_text::Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1)));
            b.shape_until_scroll(&mut self.fonts.fs, false);
            self.fonts.draw(c, &mut b, px + 16.0 * k, ry + (rh - lm.line_height) / 2.0);
            if dw > 0.0 {
                let dm = Metrics::new(12.5 * k, (12.5 * 1.3 * k).ceil());
                let mut d = self.fonts.layout(&[(detail.as_str(), attrs(t.dim, 1.0, 0))], dm, Some(dw + 2.0), Wrap::None);
                d.set_ellipsize(cosmic_text::Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1)));
                d.shape_until_scroll(&mut self.fonts.fs, false);
                self.fonts.draw(c, &mut d, px + pw - 16.0 * k - dw, ry + (rh - dm.line_height) / 2.0);
            }
            self.hits.push(((px, ry, pw, rh), hit));
        }
    }
}

/// Render a sample conversation to a PPM file (`--preview`), for checking
/// the look without a Wayland session.
pub fn preview(out: &str) -> crate::Res<()> {
    use crate::chat::{Item, Tool};
    use serde_json::json;
    let mut st = St::new(std::env::var("HOME").unwrap_or_default() + "/projects/agent-os");
    st.size = (1280, 1000);
    st.scale = 1;
    st.preview_tabs();
    let m = &mut st.chat.meta;
    m.title = "Add a liquid-glass volume OSD".into();
    m.model = "default".into();
    m.mode = "default".into();
    m.effort = "high".into();
    m.version = "2.1.341".into();
    m.context = 41_200;
    m.window = 200_000;
    m.cost = 0.37;
    m.mcp = vec![("github".into(), "connected".into()), ("linear".into(), "failed".into())];
    m.models = vec![crate::chat::Model {
        value: "default".into(),
        resolved: "claude-opus-5-5".into(),
        name: "Default (recommended)".into(),
        desc: "Opus 5.5".into(),
        auto: true,
        efforts: vec!["low".into(), "medium".into(), "high".into()],
    }];
    let c = &mut st.chat;
    c.push(Item::new(Kind::User, "Add a volume OSD that uses the glass slider, and keep it lean."));
    let mut th = Item::new(Kind::Thinking, "The bar already talks to PipeWire…");
    th.open = false;
    c.push(th);
    c.push(Item::new(
        Kind::Text,
        "I'll add a small **on-screen display** to `aosmix` instead of a new daemon:\n\n1. Listen for volume changes on the existing PulseAudio connection.\n2. Show the glass slider for 1.2 s, then hide.\n\n```rust\nfn show(level: f32) {\n    osd.set(level);\n}\n```",
    ));
    let tool = |name: &str, input: serde_json::Value, result: Option<&str>| {
        let mut it = Item::new(Kind::Tool, "");
        it.tool = Some(Tool {
            id: name.into(),
            name: name.into(),
            input,
            partial: String::new(),
            result: result.map(str::to_owned),
            error: false,
            patch: Vec::new(),
            kids: Vec::new(),
        });
        it
    };
    c.push(tool("Read", json!({"file_path": "/home/j/projects/agent-os/tools/crates/aosmix/src/pa.rs"}), Some("341 lines")));
    c.push(tool("Grep", json!({"pattern": "fn volume", "path": "tools/crates"}), Some("2 matches")));
    let mut e = tool(
        "Edit",
        json!({"file_path": "/home/j/projects/agent-os/tools/crates/aosmix/src/main.rs", "old_string": "let mut app = App {\n    pool,", "new_string": "let mut app = App {\n    osd: Osd::default(),\n    pool,"}),
        Some("ok"),
    );
    e.open = true;
    c.push(e);
    c.push(tool("Bash", json!({"command": "cargo build --release -p aosmix", "description": "Build the mixer"}), None));
    c.push(Item::new(Kind::Done, "48.2s · 6 turns"));
    c.asks.push(Ask {
        id: "x".into(),
        tool: "Bash".into(),
        input: json!({"command": "cargo build --release -p aosmix", "description": "Build the mixer"}),
        suggestions: json!([{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "cargo build:*"}], "behavior": "allow", "destination": "localSettings"}]),
        reason: String::new(),
        picks: Vec::new(),
        other: Vec::new(),
        at: std::time::Instant::now(),
    });
    let menu = std::env::var("AOSCLAUDE_MENU").ok();
    let (w, h) = (st.size.0 as usize, st.size.1 as usize);
    let mut buf = vec![0u8; w * h * 4];
    // Twice: the first pass places the header's menu anchors.
    st.paint(&mut Canvas::new(&mut buf, w, h));
    if let Some(m) = menu {
        st.menu = Some(match m.as_str() {
            "model" => Menu::Model,
            "mode" => Menu::Mode,
            _ => Menu::Mcp,
        });
        st.paint(&mut Canvas::new(&mut buf, w, h));
    }
    let bg = crate::theme::Theme::load().bg;
    Ok(std::fs::write(out, crate::draw::ppm(&buf, w, h, aosglass::mix(bg, 0x000000, 0.3)))?)
}
