//! What the window draws: the Brief (what needs you, what's worth knowing,
//! what was filed, with the selection read beside it), one thread at a time
//! (its brief, its text and the reply to send), and a new message. Layout is
//! in logical pixels times `u`; text is JetBrains Mono, so lines wrap by
//! column.

use ab_glyph::FontVec;
use aoskit::draw::{Canvas, Rgba, caps_width, text_width};
use aoskit::theme::Theme;

pub type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Row(usize),
    Done,
    Later,
    Edit,
    Tone,
    Send,
    Back,
    Sync,
    New,
    FileAll,
    Add,
    Field(usize),
    Focus,
    Brief,
    Undo,
    Draft,
    /// The status line's "? keys".
    Keys,
    /// The strip's view tabs.
    View(Mode),
}

#[derive(Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct It {
    pub id: String,
    pub lane: String,
    pub kind: String,
    pub name: String,
    pub addr: String,
    pub subject: String,
    pub date: i64,
    pub brief: String,
    pub due: String,
    pub draft: String,
    pub tone: String,
    pub atts: Vec<String>,
    pub seen: bool,
}

impl It {
    pub fn who(&self) -> &str {
        if self.name.is_empty() {
            &self.addr
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Brief,
    /// Everything kept, newest first, or what a search finds.
    All,
    Queue,
    Compose,
}

pub struct View<'a> {
    pub t: &'a Theme,
    pub font: &'a FontVec,
    /// Device pixels per logical pixel.
    pub u: f32,
    /// Logical size.
    pub w: f32,
    pub h: f32,
    pub mode: Mode,
    pub accounts: usize,
    pub agent: &'a str,
    pub busy: &'a str,
    pub err: &'a str,
    pub offset: i64,
    pub now: i64,
    /// Rows of the Brief: focus, then fyi (indices into `items`).
    pub rows: &'a [usize],
    pub focus: usize,
    pub items: &'a [It],
    pub filed: &'a [(String, usize)],
    pub later: usize,
    pub sel: usize,
    pub body: Option<&'a str>,
    pub scroll: usize,
    /// The draft being edited and the cursor (a byte offset), when editing.
    pub edit: Option<(&'a str, usize)>,
    /// The new message's fields and which has the cursor.
    pub fields: &'a [String; 3],
    pub field: usize,
    pub cursor: usize,
    /// Searching: the words typed after `/`.
    pub query: Option<&'a str>,
    /// The keys, over everything (`?`).
    pub help: bool,
    /// Something undo can take back.
    pub undo: bool,
    /// New mail the agent hasn't read yet.
    pub unsorted: usize,
    /// How far a held Send has gone (0..1).
    pub hold: f32,
    pub hover: Option<Hit>,
    pub phase: f32,
}

const M: f32 = 40.0;
const TOP: f32 = 64.0;
const FOOT: f32 = 68.0;
const BODY: f32 = 16.0;
const LH: f32 = 26.0;
const LABEL: f32 = 11.5;

/// Wrap `s` to `cols` columns: byte ranges of each line in `s`. Breaks at
/// spaces where it can, keeps hard line breaks.
pub fn wrap(s: &str, cols: usize) -> Vec<(usize, usize)> {
    let cols = cols.max(8);
    let mut out = Vec::new();
    let mut start = 0;
    for line in s.split_inclusive('\n') {
        let end = start + line.trim_end_matches('\n').len();
        let mut a = start;
        loop {
            let rest = &s[a..end];
            if rest.chars().count() <= cols {
                out.push((a, end));
                break;
            }
            let cut = rest.char_indices().nth(cols).map_or(rest.len(), |c| c.0);
            let brk = if rest.as_bytes().get(cut) == Some(&b' ') {
                Some(cut)
            } else {
                rest[..cut].rfind(' ').filter(|&b| b > 0)
            };
            let b = brk.map_or(cut, |b| b + 1);
            out.push((a, a + brk.unwrap_or(cut)));
            a += b;
        }
        start += line.len();
    }
    if s.ends_with('\n') || s.is_empty() {
        out.push((s.len(), s.len()));
    }
    out
}

/// "09:42" today, "YEST", "FRI" this week, else "JUN 3".
pub fn when(t: i64, now: i64, off: i64) -> String {
    let (d, today) = ((t + off).div_euclid(86400), (now + off).div_euclid(86400));
    let s = (t + off).rem_euclid(86400);
    match today - d {
        0 => format!("{:02}:{:02}", s / 3600, s / 60 % 60),
        1 => "yest".into(),
        2..=6 => ["thu", "fri", "sat", "sun", "mon", "tue", "wed"][d.rem_euclid(7) as usize].into(),
        _ => {
            let (_, m, dd) = crate::mime::civil(d);
            format!(
                "{} {dd}",
                [
                    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov",
                    "dec"
                ][m as usize - 1]
            )
        }
    }
}

/// A day line in all mail: today, yesterday, else the weekday and date.
pub fn when_day(t: i64, now: i64, off: i64) -> String {
    let (d, today) = ((t + off).div_euclid(86400), (now + off).div_euclid(86400));
    match today - d {
        0 => "today".into(),
        1 => "yesterday".into(),
        _ => {
            let (_, m, dd) = crate::mime::civil(d);
            let wd = ["thu", "fri", "sat", "sun", "mon", "tue", "wed"][d.rem_euclid(7) as usize];
            let mo = [
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ];
            format!("{wd} {} {dd}", mo[m as usize - 1])
        }
    }
}

/// What this message itself says: without the quoted thread below it
/// ("On … wrote:", "> " lines, a forwarded original) or the signature after "-- ".
/// Says whether anything was cut.
pub fn own(s: &str) -> (&str, bool) {
    let mut at = 0;
    let mut end = s.len();
    for l in s.split_inclusive('\n') {
        let x = l.trim();
        let quote = x.starts_with('>')
            || x.ends_with("wrote:")
            || x.ends_with("escribió:")
            || x.starts_with("-----Original Message")
            || x.starts_with("---------- Forwarded")
            || l.trim_end_matches(['\r', '\n']) == "-- ";
        if quote && at > 0 {
            end = at;
            break;
        }
        at += l.len();
    }
    let own = s[..end].trim_end();
    (own, own.len() < s.trim_end().len())
}

/// At most `n` characters, with an ellipsis when cut.
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_owned();
    }
    s.chars().take(n.saturating_sub(1)).collect::<String>() + "…"
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
    hits: Vec<(Rect, Hit)>,
}

impl P<'_, '_> {
    fn col(&self, c: u32) -> Rgba {
        Rgba::hex(c, 1.0)
    }
    fn fill(&mut self, (x, y, w, h): Rect, c: Rgba) {
        let u = self.v.u;
        self.c.solid(
            (x * u).round(),
            (y * u).round(),
            (w * u).round(),
            (h * u).round(),
            c,
        );
    }
    fn ticks(&mut self, (x, y, w, h): Rect, c: u32) {
        let u = self.v.u;
        let r = (
            (x * u).round(),
            (y * u).round(),
            (w * u).round(),
            (h * u).round(),
        );
        self.c
            .ticks(r, (10.0 * u).round(), u.round().max(1.0), Rgba::hex(c, 1.0));
    }
    fn text(&mut self, size: f32, x: f32, cy: f32, s: &str, c: u32) {
        let u = self.v.u;
        self.c
            .text(self.v.font, size * u, x * u, cy * u, s, Rgba::hex(c, 1.0));
    }
    fn caps(&mut self, x: f32, cy: f32, s: &str, c: u32) -> f32 {
        let u = self.v.u;
        self.c
            .caps(self.v.font, LABEL * u, x * u, cy * u, s, Rgba::hex(c, 1.0))
            / u
    }
    fn caps_w(&self, s: &str) -> f32 {
        caps_width(self.v.font, LABEL * self.v.u, s) / self.v.u
    }
    fn adv(&self, size: f32) -> f32 {
        text_width(self.v.font, size, "M")
    }
    /// A chip: solid colour with background-coloured caps.
    fn chip(&mut self, x: f32, cy: f32, s: &str, c: u32) -> f32 {
        let w = self.caps_w(s) + 16.0;
        self.fill((x, cy - 10.0, w, 20.0), self.col(c));
        self.caps(x + 8.0, cy, s, self.v.t.bg);
        w
    }
    /// A button with a key hint; returns its width.
    fn button(&mut self, x: f32, y: f32, key: &str, label: &str, hit: Hit, primary: bool) -> f32 {
        let t = *self.v.t;
        let kw = if key.is_empty() {
            0.0
        } else {
            self.adv(LABEL) * key.chars().count() as f32 + 14.0
        };
        let w = kw + self.caps_w(label) + 32.0 + if kw > 0.0 { 10.0 } else { 0.0 };
        let r = (x, y, w, 40.0);
        let hover = self.v.hover == Some(hit);
        let (fill, fg) = if primary {
            (t.accent, t.bg)
        } else {
            (t.light, t.fg)
        };
        let u = self.v.u;
        self.c
            .slab((r.0 * u, r.1 * u, r.2 * u, r.3 * u), (fill, 1.0), hover, &t);
        if primary && self.v.hold > 0.0 {
            // A held Send fills from the left; let go early and nothing is sent.
            self.fill(
                (x, y, w * self.v.hold, 40.0),
                self.col(aoskit::mix(t.accent, t.text, 0.55)),
            );
        }
        let mut px = x + 16.0;
        if kw > 0.0 {
            self.fill(
                (px, y + 10.0, kw, 20.0),
                self.col(if primary { t.bg } else { t.dark }),
            );
            self.text(
                LABEL,
                px + 7.0,
                y + 20.0,
                key,
                if primary { t.accent } else { t.text },
            );
            px += kw + 10.0;
        }
        self.caps(px, y + 20.0, label, fg);
        self.hits.push((r, hit));
        w
    }
    /// Lines of `s` wrapped into `w`, from line `skip`, at most `max`; the y after.
    #[allow(clippy::too_many_arguments)]
    fn para(
        &mut self,
        s: &str,
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        lh: f32,
        c: u32,
        skip: usize,
        max: usize,
    ) -> f32 {
        let cols = (w / self.adv(size)).floor() as usize;
        let mut y = y;
        for &(a, b) in wrap(s, cols).iter().skip(skip).take(max) {
            self.text(size, x, y + lh / 2.0, &s[a..b], c);
            y += lh;
        }
        y
    }
    /// Does `s` run past `skip + max` lines at this width?
    fn more(&self, s: &str, w: f32, size: f32, skip: usize, max: usize) -> bool {
        wrap(s, (w / self.adv(size)).floor() as usize).len() > skip + max
    }
    fn trace(&mut self, r: Rect) {
        let u = self.v.u;
        let r = (r.0 * u, r.1 * u, r.2 * u, r.3 * u);
        self.c.trace(
            r,
            aoskit::Trace::Think,
            self.v.phase,
            (1.3 * u).max(1.0),
            Rgba::hex(self.v.t.signal, 1.0),
        );
    }
}

pub fn paint(c: &mut Canvas, v: &View) -> Vec<(Rect, Hit)> {
    let t = *v.t;
    c.sheet(Rgba::hex(t.bg, 1.0), Rgba::hex(t.dim, 1.0), v.u);
    let mut p = P {
        c,
        v,
        hits: Vec::new(),
    };
    // The strip: name, what's going on, the agent at work.
    let cy = TOP / 2.0 + 4.0;
    let mut x = M + p.caps(M, cy, "mail", t.text) + 28.0;
    // The two views, Brief first; Tab switches.
    if v.accounts > 0 && matches!(v.mode, Mode::Brief | Mode::All) {
        for (label, m) in [("brief", Mode::Brief), ("all mail", Mode::All)] {
            let w = p.caps_w(label);
            let on = v.mode == m;
            p.caps(x, cy, label, if on { t.text } else { t.dim });
            if on {
                p.fill((x, cy + 12.0, w, 2.0), p.col(t.accent));
            }
            p.hits
                .push(((x - 8.0, cy - 16.0, w + 16.0, 32.0), Hit::View(m)));
            x += w + 22.0;
        }
        x += 10.0;
    }
    let busy = !v.busy.is_empty();
    let status = if v.accounts == 0 {
        "no account yet".to_owned()
    } else if !v.err.is_empty() {
        v.err.to_owned()
    } else {
        let n = v.rows[..v.focus].len();
        match v.mode {
            Mode::All if v.query.is_some() => format!("/ {}_", v.query.unwrap_or("")),
            Mode::All => "? keys".into(),
            Mode::Brief => format!(
                "{} need you{} · ? keys",
                n,
                if v.later > 0 {
                    format!(" · {} later", v.later)
                } else {
                    String::new()
                }
            ),
            Mode::Queue => format!(
                "focus {} / {}",
                (v.sel + 1).min(v.rows.len()),
                if v.sel < v.focus {
                    v.focus
                } else {
                    v.rows.len() - v.focus
                }
            ),
            Mode::Compose => "new message".into(),
        }
    };
    let ecol = if !v.err.is_empty() {
        t.red
    } else if v.query.is_some() {
        t.text
    } else {
        t.dim
    };
    let room = v.w - x - M - 260.0;
    let mut st = status.clone();
    while p.caps_w(&st) > room && st.len() > 4 {
        st.pop();
    }
    let sw = p.caps(x, cy, &st, ecol);
    if st.ends_with("? keys") {
        p.hits
            .push(((x - 8.0, cy - 16.0, sw + 16.0, 32.0), Hit::Keys));
    }
    let right = v.w - M;
    if busy {
        let label = match v.busy {
            "sorting" => format!(
                "{} sorting",
                if v.agent.is_empty() { "agent" } else { v.agent }
            ),
            "drafting" => format!(
                "{} drafting",
                if v.agent.is_empty() { "agent" } else { v.agent }
            ),
            b => b.to_owned(),
        };
        let w = p.caps_w(&label);
        p.caps(right - w, cy, &label, t.signal);
        p.trace((right - w - 110.0, cy - 8.0, 96.0, 16.0));
        if v.undo {
            let uw = p.caps_w("undo") + 32.0 + p.adv(LABEL) + 24.0;
            p.button(
                right - w - 126.0 - uw,
                cy - 20.0,
                "z",
                "undo",
                Hit::Undo,
                false,
            );
        }
    } else if matches!(v.mode, Mode::Brief | Mode::All) && v.accounts > 0 {
        // Right to left: sync, new, then undo and the agent's brief when they apply.
        let mut bx = right;
        let mut put = |p: &mut P, key: &str, label: &str, hit: Hit, primary: bool| {
            bx -= p.caps_w(label) + 32.0 + p.adv(LABEL) * key.chars().count() as f32 + 24.0;
            p.button(bx, cy - 20.0, key, label, hit, primary);
            bx -= 8.0;
        };
        put(&mut p, "s", "sync", Hit::Sync, false);
        put(&mut p, "n", "new", Hit::New, false);
        if v.undo {
            put(&mut p, "z", "undo", Hit::Undo, false);
        }
        if v.unsorted > 0 && !v.agent.is_empty() {
            let label = format!("brief {} new", v.unsorted);
            put(&mut p, "b", &label, Hit::Brief, true);
        }
    }
    match v.mode {
        Mode::Brief if v.accounts == 0 => welcome(&mut p),
        Mode::Brief => brief(&mut p),
        Mode::All => all(&mut p),
        Mode::Queue => queue(&mut p),
        Mode::Compose => compose(&mut p),
    }
    if v.help {
        p.hits.clear();
        help(&mut p);
    }
    p.hits
}

fn welcome(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let (x, y, w) = (M, TOP + 40.0, (v.w - 2.0 * M).min(760.0));
    p.text(28.0, x, y + 20.0, "Your inbox, briefed.", t.text);
    let s = "Add an account and new mail arrives sorted: lists and alerts filed out of the way, people first. When you want, your agent reads what's new (B) and tells you what needs you, one thread at a time, and drafts a reply in your voice (D). It runs only when you ask. Nothing is ever sent unless you hold Send.";
    let y = p.para(s, x, y + 60.0, w, BODY, LH, t.fg, 0, 20);
    let note = if v.agent.is_empty() {
        "No agent installed: mail is still sorted by simple rules. Turn one on in Settings > Modules."
    } else {
        ""
    };
    let y = p.para(note, x, y + 12.0, w, 13.0, 22.0, t.dim, 0, 4);
    p.button(x, y + 24.0, "a", "add account", Hit::Add, true);
}

fn row_h() -> f32 {
    62.0
}

fn brief(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let top = TOP + 12.0;
    let lw = ((v.w - 2.0 * M) * 0.44).clamp(380.0, 640.0);
    let bottom = v.h - M;
    // Left: needs you, worth knowing, filed.
    let (x, mut y) = (M, top);
    let fil: usize = v.filed.iter().map(|f| f.1).sum();
    let fyi = v.rows.len() - v.focus;
    let filed_h = 58.0;
    let avail = bottom - y - filed_h - 14.0;
    let fh =
        (110.0 + v.focus.max(1) as f32 * row_h()).min(avail * if fyi > 0 { 0.62 } else { 1.0 });
    let sections = [
        (0, v.focus, "need you", fh),
        (v.focus, v.rows.len(), "worth knowing", avail - fh - 14.0),
    ];
    for (si, &(a, b, label, h)) in sections.iter().enumerate() {
        if si == 1 && a == b {
            break;
        }
        p.fill((x, y, lw, h), p.col(t.dark));
        p.ticks((x, y, lw, h), t.dim);
        let n = b - a;
        let big = if si == 0 { 44.0 } else { 26.0 };
        p.text(big, x + 24.0, y + 40.0, &n.to_string(), t.text);
        p.caps(
            x + 30.0 + p.adv(big) * n.to_string().len() as f32,
            y + 42.0,
            label,
            if si == 0 { t.text } else { t.dim },
        );
        let mut ry = y + 76.0;
        if n == 0 && si == 0 {
            p.text(
                14.0,
                x + 24.0,
                ry + 20.0,
                if v.busy.is_empty() {
                    "Nothing needs you. Enjoy it."
                } else {
                    "Reading your mail…"
                },
                t.dim,
            );
        }
        let fit = ((y + h - ry - 8.0) / row_h()).floor().max(0.0) as usize;
        // Keep the selection in view.
        let first = if v.sel >= a && v.sel < b {
            (v.sel - a + 1).saturating_sub(fit)
        } else {
            0
        };
        for r in (a + first..b).take(fit) {
            row(p, r, x, ry, lw, false);
            ry += row_h();
        }
        y += h + 14.0;
    }
    // Filed: counts by kind; F archives them all.
    let fy = bottom - filed_h;
    p.fill((x, fy, lw, filed_h), p.col(t.dark));
    p.ticks((x, fy, lw, filed_h), t.dim);
    let mut fx =
        x + 24.0 + p.caps(x + 24.0, fy + filed_h / 2.0, &format!("filed {fil}"), t.dim) + 18.0;
    let kinds: Vec<String> = v.filed.iter().map(|(k, n)| format!("{k} {n}")).collect();
    let kinds = kinds.join(" · ");
    let room = lw - (fx - x) - if fil > 0 { 150.0 } else { 24.0 };
    let mut k = kinds.clone();
    while p.caps_w(&k) > room && !k.is_empty() {
        k.pop();
    }
    fx += p.caps(fx, fy + filed_h / 2.0, &k, t.fg);
    let _ = fx;
    if fil > 0 {
        let w = p.caps_w("file all") + p.adv(LABEL) + 56.0;
        p.button(
            x + lw - 9.0 - w,
            fy + 9.0,
            "f",
            "file all",
            Hit::FileAll,
            false,
        );
    }
    side(p, x + lw + 24.0, top, bottom);
}

/// One row: unread mark, deadline, the brief (or subject), who and when.
fn row(p: &mut P, r: usize, x: f32, ry: f32, lw: f32, lane: bool) {
    let v = p.v;
    let t = *v.t;
    let it = &v.items[v.rows[r]];
    let rr = (x + 8.0, ry, lw - 16.0, row_h() - 4.0);
    let sel = r == v.sel;
    if sel {
        p.fill(rr, p.col(aoskit::mix(t.dark, t.accent, 0.14)));
        p.fill((rr.0, rr.1, 2.0, rr.3), p.col(t.accent));
    } else if v.hover == Some(Hit::Row(r)) {
        p.fill(rr, p.col(aoskit::mix(t.dark, t.text, 0.05)));
    }
    let mut cx = x + 24.0;
    if !it.seen {
        p.fill((x + 13.0, ry + 15.0, 5.0, 5.0), p.col(t.accent));
    }
    if !it.due.is_empty() {
        cx += p.chip(cx, ry + 20.0, &it.due, t.signal) + 12.0;
    }
    let head = if it.brief.is_empty() {
        &it.subject
    } else {
        &it.brief
    };
    let cols = ((x + lw - 24.0 - cx) / p.adv(15.0)).floor() as usize;
    p.text(
        15.0,
        cx,
        ry + 20.0,
        &clip(head, cols),
        if sel { t.text } else { t.fg },
    );
    let mut when = if lane {
        // The day is on its own line above.
        let s = (it.date + v.offset).rem_euclid(86400);
        format!("{:02}:{:02}", s / 3600, s / 60 % 60)
    } else {
        when(it.date, v.now, v.offset)
    };
    if lane {
        // All mail: where each one is.
        let l = match it.lane.as_str() {
            "focus" => "needs you",
            "fyi" => "worth knowing",
            "filed" if !it.kind.is_empty() && it.kind != "earlier" => &it.kind,
            l => l,
        };
        when = format!("{l} · {when}");
    }
    let ww = p.caps_w(&when);
    p.caps(x + lw - 24.0 - ww, ry + 42.0, &when, t.dim);
    let sub = format!("{} · {}", it.who(), it.subject);
    let cols = ((lw - 72.0 - ww) / p.adv(12.5)).floor() as usize;
    p.text(12.5, x + 24.0, ry + 42.0, &clip(&sub, cols), t.dim);
    p.hits.push((rr, Hit::Row(r)));
}

/// Right of a list: the selection, read, with what to do with it.
fn side(p: &mut P, rx: f32, top: f32, bottom: f32) {
    let v = p.v;
    let t = *v.t;
    let rw = v.w - M - rx;
    if rw < 260.0 {
        return;
    }
    p.fill((rx, top, rw, bottom - top), p.col(t.dark));
    p.ticks((rx, top, rw, bottom - top), t.accent);
    let Some(&i) = v.rows.get(v.sel) else {
        p.caps(rx + 30.0, top + 40.0, "nothing selected", t.dim);
        return;
    };
    let it = &v.items[i];
    reader(
        p,
        it,
        (rx + 30.0, top + 28.0, rw - 60.0, bottom - top - 56.0),
        false,
    );
    let by = bottom - 28.0 - 40.0;
    let mut bx = rx + 30.0;
    let focus = matches!(it.lane.as_str(), "focus" | "later" | "new");
    bx += p.button(
        bx,
        by,
        "⏎",
        if focus { "open" } else { "read" },
        Hit::Edit,
        true,
    ) + 8.0;
    bx += p.button(bx, by, "e", "done", Hit::Done, false) + 8.0;
    if focus {
        p.button(bx, by, "l", "later", Hit::Later, false);
    } else {
        p.button(bx, by, "i", "needs me", Hit::Focus, false);
    }
}

/// All mail: one list, newest first, with a line for each day.
fn all(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let top = TOP + 12.0;
    let bottom = v.h - M;
    let lw = ((v.w - 2.0 * M) * 0.44).clamp(380.0, 640.0);
    let x = M;
    p.fill((x, top, lw, bottom - top), p.col(t.dark));
    p.ticks((x, top, lw, bottom - top), t.dim);
    let n = v.rows.len();
    p.text(44.0, x + 24.0, top + 40.0, &n.to_string(), t.text);
    let label = if v.query.is_some_and(|q| !q.is_empty()) {
        "found"
    } else {
        "all mail"
    };
    p.caps(
        x + 30.0 + p.adv(44.0) * n.to_string().len() as f32,
        top + 42.0,
        label,
        t.text,
    );
    if n == 0 {
        let s = if v.query.is_some() {
            "Nothing matches."
        } else {
            "No mail kept yet."
        };
        p.text(14.0, x + 24.0, top + 96.0, s, t.dim);
    }
    // Rows and day lines share the height; keep the selection in view.
    let day = |r: usize| (v.items[v.rows[r]].date + v.offset).div_euclid(86400);
    let (y0, y1) = (top + 76.0, bottom - 8.0);
    let mut first = 0;
    loop {
        let mut h = 0.0;
        let mut last = None;
        for r in first..=v.sel.min(n.saturating_sub(1)) {
            if last != Some(day(r)) {
                h += 30.0;
                last = Some(day(r));
            }
            h += row_h();
        }
        if h <= y1 - y0 || first >= v.sel {
            break;
        }
        first += 1;
    }
    let mut ry = y0;
    let mut last = None;
    for r in first..n {
        if last != Some(day(r)) {
            if ry + 30.0 + row_h() > y1 {
                break;
            }
            last = Some(day(r));
            let d = when_day(v.items[v.rows[r]].date, v.now, v.offset);
            p.caps(x + 24.0, ry + 16.0, &d, t.dim);
            p.fill(
                (
                    x + 32.0 + p.caps_w(&d),
                    ry + 16.0,
                    lw - 56.0 - p.caps_w(&d),
                    1.0,
                ),
                p.col(aoskit::mix(t.dark, t.dim, 0.4)),
            );
            ry += 30.0;
        }
        if ry + row_h() > y1 {
            break;
        }
        row(p, r, x, ry, lw, true);
        ry += row_h();
    }
    side(p, x + lw + 24.0, top, bottom);
}

/// The keys, over the window.
fn help(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let keys = [
        ("⏎", "open the thread · edit the reply"),
        ("tab", "brief / all mail"),
        ("/", "search all mail"),
        ("↑ ↓", "move"),
        ("e", "done (archive)"),
        ("# del", "delete"),
        ("l", "later: back tomorrow morning"),
        ("i", "needs me"),
        ("u", "read / unread"),
        ("z", "undo"),
        ("b", "agent: brief what's new"),
        ("d", "agent: draft a reply"),
        ("t", "agent: another tone"),
        ("r", "write the reply yourself"),
        ("⇧⏎ hold", "send"),
        ("v", "the original, in the browser"),
        ("p", "save the attachments"),
        ("n", "new message"),
        ("s", "check for mail"),
        ("f", "file all filed"),
        ("esc", "back · close"),
    ];
    let w = 560.0;
    let h = 64.0 + keys.len() as f32 * 26.0;
    let (x, y) = ((v.w - w) / 2.0, ((v.h - h) / 2.0).max(TOP));
    p.fill((x, y, w, h), p.col(t.light));
    p.ticks((x, y, w, h), t.accent);
    p.caps(x + 28.0, y + 30.0, "keys · ? to close", t.text);
    for (n, (k, d)) in keys.iter().enumerate() {
        let ky = y + 62.0 + n as f32 * 26.0;
        p.caps(x + 28.0, ky, k, t.accent);
        p.text(13.5, x + 150.0, ky, d, t.fg);
    }
}

/// The thread: who, when, subject, brief, its text and (in focus) the reply.
fn reader(p: &mut P, it: &It, (x, y, w, h): Rect, full: bool) {
    let v = p.v;
    let t = *v.t;
    let head = format!("{} · {}", it.who(), when(it.date, v.now, v.offset));
    p.caps(x, y + 8.0, &head, t.accent);
    if full && !it.addr.is_empty() && it.addr != it.who() {
        let hw = p.caps_w(&head);
        p.caps(x + hw + 16.0, y + 8.0, &it.addr, t.dim);
    }
    let size = if full { 24.0 } else { 19.0 };
    let mut yy = p.para(&it.subject, x, y + 24.0, w, size, size * 1.4, t.text, 0, 2) + 10.0;
    if !it.brief.is_empty() {
        let bw = p.caps_w("brief") + 16.0;
        let bh = 22.0
            * wrap(&it.brief, ((w - bw - 36.0) / p.adv(14.0)) as usize)
                .len()
                .min(3) as f32
            + 20.0;
        p.fill((x, yy, w, bh), p.col(t.light));
        p.chip(x + 14.0, yy + 21.0, "brief", t.signal);
        p.para(
            &it.brief,
            x + 14.0 + bw + 12.0,
            yy + 10.0,
            w - bw - 40.0,
            14.0,
            22.0,
            t.text,
            0,
            3,
        );
        yy += bh + 18.0;
    }
    if !it.atts.is_empty() {
        let a = format!(
            "{} attached: {} · p to save",
            it.atts.len(),
            it.atts.join(", ")
        );
        yy = p.para(&a, x, yy, w, 12.5, 20.0, t.dim, 0, 2) + 8.0;
    }
    let reply = matches!(it.lane.as_str(), "focus" | "later" | "new");
    let draft_h = if reply {
        let d = v.edit.map_or(it.draft.as_str(), |e| e.0);
        let (ds, dl) = if full { (BODY, LH) } else { (14.0, 22.0) };
        let lines = wrap(
            if d.is_empty() { " " } else { d },
            (((w - 48.0) / p.adv(ds)) as usize).min(96),
        )
        .len();
        (lines.clamp(2, if full { 10 } else { 5 }) as f32 * dl + 58.0).min(h * 0.45)
    } else {
        0.0
    };
    let foot = if full { 0.0 } else { 72.0 };
    let body_bottom = y + h - draft_h - foot - if reply { 20.0 } else { 0.0 };
    let (body, cut) = own(v.body.unwrap_or("…"));
    let max = ((body_bottom - yy) / LH).floor().max(0.0) as usize;
    let (bs, bl) = if full { (BODY, LH) } else { (14.0, 22.0) };
    let max = if full {
        max
    } else {
        ((body_bottom - yy) / bl).floor().max(0.0) as usize
    };
    let (bw, skip) = (w.min(p.adv(bs) * 92.0), if full { v.scroll } else { 0 });
    p.para(body, x, yy, bw, bs, bl, t.fg, skip, max);
    if p.more(body, bw, bs, skip, max) {
        let hint = if full {
            "more · pgdn"
        } else {
            "more · enter"
        };
        p.caps(x + w - p.caps_w(hint), body_bottom - 10.0, hint, t.dim);
    } else if cut {
        let hint = "quoted text hidden · v for the original";
        p.caps(x + w - p.caps_w(hint), body_bottom - 10.0, hint, t.dim);
    }
    if reply {
        let dy = y + h - draft_h - foot;
        let r = (x, dy, w, draft_h);
        p.fill(r, p.col(t.bg));
        p.ticks(r, if v.edit.is_some() { t.accent } else { t.signal });
        let lbl = match (it.draft.is_empty() && v.edit.is_none(), v.agent.is_empty()) {
            (true, true) => "no draft yet · r to write".to_owned(),
            (true, false) => format!("no draft yet · r to write · d for {}", v.agent),
            _ => "reply".to_owned(),
        };
        let lbl = lbl.as_str();
        let lw = p.caps(x + 22.0, dy + 22.0, lbl, t.signal);
        if full {
            let note = if v.edit.is_some() {
                "editing · esc to stop"
            } else {
                "r to edit · d to redraft"
            };
            p.caps(x + 22.0 + lw + 16.0, dy + 22.0, note, t.dim);
            let tones = ["brief", "warm", "formal"];
            let mut tx = x + w - 22.0;
            for tn in tones.iter().rev() {
                let tw = p.caps_w(tn);
                tx -= tw;
                let on = it.tone == *tn || it.tone.is_empty() && *tn == "brief";
                p.caps(tx, dy + 22.0, tn, if on { t.text } else { t.dim });
                tx -= 18.0;
            }
            let tw = p.caps_w("t tone");
            p.caps(tx - tw, dy + 22.0, "t tone", t.dim);
            p.hits
                .push(((tx - tw, dy + 8.0, x + w - tx + tw, 28.0), Hit::Tone));
        }
        let d = v.edit.map_or(it.draft.as_str(), |e| e.0);
        let (ds, dl) = if full { (BODY, LH) } else { (14.0, 22.0) };
        let cols = (((w - 48.0) / p.adv(ds)).floor() as usize).min(96);
        let lines = wrap(d, cols);
        let fit = ((draft_h - 52.0) / dl).floor().max(1.0) as usize;
        // Keep the cursor's line in view.
        let cl = v.edit.map_or(0, |(_, c)| {
            lines.iter().rposition(|l| l.0 <= c).unwrap_or(0)
        });
        let first = (cl + 1).saturating_sub(fit);
        let mut ly = dy + 40.0;
        for (n, &(a, b)) in lines.iter().enumerate().skip(first).take(fit) {
            p.text(ds, x + 22.0, ly + dl / 2.0, &d[a..b], t.text);
            if let Some((_, c)) = v.edit
                && n == cl
            {
                let col = d[a..c.min(b).max(a)].chars().count() as f32;
                p.fill(
                    (x + 22.0 + col * p.adv(ds), ly + 4.0, 2.0, dl - 8.0),
                    p.col(t.accent),
                );
            }
            ly += dl;
        }
        p.hits.push((r, Hit::Edit));
    }
}

fn queue(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let (x, y) = (M, TOP + 12.0);
    let (w, h) = (v.w - 2.0 * M, v.h - y - FOOT - M + 12.0);
    p.fill((x, y, w, h), p.col(t.dark));
    p.ticks((x, y, w, h), t.accent);
    let Some(&i) = v.rows.get(v.sel) else {
        p.text(22.0, x + 44.0, y + 60.0, "All clear.", t.text);
        p.text(
            14.0,
            x + 44.0,
            y + 96.0,
            "Nothing else needs you. Esc goes back to the brief.",
            t.dim,
        );
        p.button(x, v.h - M - 40.0, "esc", "brief", Hit::Back, false);
        return;
    };
    let it = &v.items[i];
    reader(p, it, (x + 44.0, y + 34.0, w - 88.0, h - 60.0), true);
    let by = v.h - M - 40.0;
    let mut bx = x;
    bx += p.button(bx, by, "esc", "brief", Hit::Back, false) + 8.0;
    bx += p.button(bx, by, "e", "done", Hit::Done, false) + 8.0;
    let focus = matches!(it.lane.as_str(), "focus" | "later" | "new");
    if focus {
        bx += p.button(bx, by, "l", "later", Hit::Later, false) + 8.0;
        bx += p.button(bx, by, "r", "write", Hit::Edit, false) + 8.0;
        if !v.agent.is_empty() {
            bx += p.button(bx, by, "d", "draft", Hit::Draft, false) + 8.0;
        }
    }
    if v.undo {
        p.button(bx, by, "z", "undo", Hit::Undo, false);
    }
    if focus {
        let label = "send";
        let sw = p.caps_w(label) + p.adv(LABEL) * 2.0 + 56.0;
        let hint = "hold to send";
        let hw = p.caps_w(hint);
        let sx = x + w - sw;
        p.caps(sx - hw - 16.0, by + 20.0, hint, t.dim);
        p.button(sx, by, "⇧⏎", label, Hit::Send, true);
    } else {
        p.button(bx, by, "i", "needs me", Hit::Focus, false);
    }
}

fn compose(p: &mut P) {
    let v = p.v;
    let t = *v.t;
    let (x, y) = (M, TOP + 12.0);
    let (w, h) = (v.w - 2.0 * M, v.h - y - FOOT - M + 12.0);
    p.fill((x, y, w, h), p.col(t.dark));
    p.ticks((x, y, w, h), t.accent);
    let labels = ["to", "subject", ""];
    let mut fy = y + 34.0;
    for (n, l) in labels.iter().enumerate() {
        let on = v.field == n;
        let fx = x + 44.0;
        let fw = w - 88.0;
        if n < 2 {
            p.caps(fx, fy + 18.0, l, if on { t.accent } else { t.dim });
            let lx = fx + 110.0;
            let s = &v.fields[n];
            p.text(BODY, lx, fy + 18.0, s, t.text);
            if on {
                let col = s[..v.cursor.min(s.len())].chars().count() as f32;
                p.fill(
                    (lx + col * p.adv(BODY), fy + 6.0, 2.0, 24.0),
                    p.col(t.accent),
                );
            }
            p.fill(
                (fx, fy + 38.0, fw, 1.0),
                p.col(if on { t.accent } else { t.light }),
            );
            p.hits.push(((fx, fy, fw, 40.0), Hit::Field(n)));
            fy += 56.0;
        } else {
            let bh = y + h - 24.0 - fy;
            let r = (fx, fy, fw, bh);
            p.fill(r, p.col(t.bg));
            p.ticks(r, if on { t.accent } else { t.dim });
            let s = &v.fields[2];
            let cols = (((fw - 44.0) / p.adv(BODY)).floor() as usize).min(96);
            let lines = wrap(s, cols);
            let fit = ((bh - 40.0) / LH).floor().max(1.0) as usize;
            let cl = lines.iter().rposition(|l| l.0 <= v.cursor).unwrap_or(0);
            let first = if on { (cl + 1).saturating_sub(fit) } else { 0 };
            let mut ly = fy + 20.0;
            for (k, &(a, b)) in lines.iter().enumerate().skip(first).take(fit) {
                p.text(BODY, fx + 22.0, ly + LH / 2.0, &s[a..b], t.text);
                if on && k == cl {
                    let col = s[a..v.cursor.clamp(a, b)].chars().count() as f32;
                    p.fill(
                        (fx + 22.0 + col * p.adv(BODY), ly + 4.0, 2.0, LH - 8.0),
                        p.col(t.accent),
                    );
                }
                ly += LH;
            }
            if s.is_empty() && !on {
                p.text(
                    BODY,
                    fx + 22.0,
                    fy + 20.0 + LH / 2.0,
                    "Write your message.",
                    t.dim,
                );
            }
            p.hits.push((r, Hit::Field(2)));
        }
    }
    let by = v.h - M - 40.0;
    p.button(x, by, "esc", "discard", Hit::Back, false);
    let sw = p.caps_w("send") + p.adv(LABEL) * 2.0 + 56.0;
    let hw = p.caps_w("hold to send");
    p.caps(x + w - sw - hw - 16.0, by + 20.0, "hold to send", t.dim);
    p.button(x + w - sw, by, "⇧⏎", "send", Hit::Send, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps() {
        let s = "hello world this is\nshort";
        let l: Vec<&str> = wrap(s, 11).iter().map(|&(a, b)| &s[a..b]).collect();
        assert_eq!(l, ["hello world", "this is", "short"]);
        let s = "abcdefghijklmnopqrstuvwxyz";
        assert_eq!(wrap(s, 10).len(), 3);
        assert_eq!(wrap("a\n", 10), [(0, 1), (2, 2)]);
        assert_eq!(when(86400 * 3 + 3600, 86400 * 3 + 7200, 0), "01:00");
        assert_eq!(
            own("Yes.\n\nOn Tue, Maya wrote:\n> Can you sign?"),
            ("Yes.", true)
        );
        assert_eq!(own("Hi\n-- \nMe"), ("Hi", true));
        assert_eq!(
            own("> a quote first\nreply"),
            ("> a quote first\nreply", false)
        );
    }
}
