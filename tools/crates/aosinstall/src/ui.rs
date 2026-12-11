//! Painting and hit testing, in layout units (`k` device pixels each). One
//! centred column; a header with the step marks, a footer with the buttons.
//! Instrument: flat ink, corner ticks, spaced capitals, nothing rounded.

use ab_glyph::FontVec;
use aoskit::draw::{Canvas, Rgba, caps_width, text_width};
use aoskit::mix;
use aoskit::theme::Theme;
use aosset::net;

use crate::model::{Model, Run, STEPS, Screen, size};

pub type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Field {
    User,
    Host,
    Pass,
    Pass2,
    Search,
    KbTest,
    WifiPass,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Next,
    Back,
    Shell,
    Field(Field),
    ShowPass,
    Wifi(usize),
    Join,
    Rescan,
    Tab(usize),
    /// An entry of the open pick list, by its index in the full list.
    Pick(usize),
    Disk(usize),
    Module(usize),
    Snapshots,
    Change(Screen),
    Install,
    Details,
    Restart,
    Retry,
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .rev()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

pub const TABS: [&str; 3] = ["Language", "Keyboard", "Time zone"];
pub const ROW: f32 = 40.0;

const TIPS: [(&str, &str); 6] = [
    (
        "Every key, one place",
        "Super+H lists every keybind, and Super+Space finds anything.",
    ),
    (
        "A companion on any device",
        "Open the companion app on a tablet or laptop to run the desktop from it.",
    ),
    (
        "Snapshots before every change",
        "Each update takes a snapshot; boot one from the menu to step back.",
    ),
    (
        "Built for this machine",
        "Every desktop tool is compiled for your exact CPU while you wait.",
    ),
    (
        "Nothing idles",
        "Services start when something needs them and stop when it's done.",
    ),
    (
        "Modules, not bloat",
        "Turn features on and off in Settings; what you don't use isn't there.",
    ),
];

/// Everything a frame shows that isn't in the model.
pub struct View<'a> {
    pub m: &'a Model,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub bold: &'a FontVec,
    /// Device pixels per layout unit, and the layout size.
    pub k: f32,
    pub w: f32,
    pub h: f32,
    pub screen: Screen,
    /// The step marker, gliding between steps.
    pub marker: f32,
    /// Seconds since the installer opened: for the ambient motion.
    pub time: f32,
    pub hover: Option<Hit>,
    /// How far the hovered control has swelled (0 to 1).
    pub hov: f32,
    pub focus: Option<Field>,
    pub caret: bool,
    pub tab: usize,
    pub query: &'a str,
    /// The open list's matching entries (indices into the full list) and the first shown.
    pub items: &'a [usize],
    pub top: usize,
    pub net: &'a net::State,
    /// How the machine is online, if it is.
    pub online: Option<&'a str>,
    pub wifi: Option<usize>,
    pub wifi_pass: &'a str,
    pub note: &'a str,
    pub show_pass: bool,
    pub kbtest: &'a str,
    /// Each module's switch (0 off to 1 on, sprung), then snapshots'.
    pub knobs: &'a [f32],
    /// Hold-to-install, 0 to 1.
    pub hold: f32,
    /// Shown progress, sprung toward the real one (0 to 100).
    pub progress: f32,
    /// Seconds the install has run.
    pub elapsed: u64,
    pub details: bool,
    pub log: &'a [String],
}

pub struct Out {
    pub hits: Vec<(Rect, Hit)>,
    /// Rows the open list shows.
    pub rows: usize,
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
    hits: Vec<(Rect, Hit)>,
    x0: f32,
    cw: f32,
}

fn shade(c: u32, a: f32) -> Rgba {
    Rgba::hex(c, a)
}

impl P<'_, '_> {
    fn rect(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let k = self.v.k;
        self.c.rect(x * k, y * k, w * k, h * k, col);
    }
    fn grad(&mut self, (x, y, w, h): Rect, a: Rgba, b: Rgba, up: bool) {
        let k = self.v.k;
        self.c.grad(x * k, y * k, w * k, h * k, (a, b), up);
    }
    fn line(&mut self, a: (f32, f32), b: (f32, f32), r: f32, col: Rgba) {
        let k = self.v.k;
        self.c
            .line((a.0 * k, a.1 * k), (b.0 * k, b.1 * k), r * k, col);
    }
    fn font(&self, bold: bool) -> &FontVec {
        if bold { self.v.bold } else { self.v.font }
    }
    fn width(&self, size: f32, s: &str, bold: bool) -> f32 {
        text_width(self.font(bold), size, s)
    }
    fn text(&mut self, x: f32, cy: f32, size: f32, s: &str, col: Rgba, bold: bool) -> f32 {
        let k = self.v.k;
        let f = if bold { self.v.bold } else { self.v.font };
        self.c.text(f, size * k, x * k, cy * k, s, col);
        text_width(f, size, s)
    }
    /// Shorten `s` with an ellipsis to fit `max`.
    fn fit(&self, size: f32, s: &str, max: f32, bold: bool) -> String {
        if self.width(size, s, bold) <= max {
            return s.into();
        }
        let mut out: String = s.into();
        while out.pop().is_some() {
            let o = out.trim_end().to_owned() + "…";
            if self.width(size, &o, bold) <= max {
                return o;
            }
        }
        out
    }
    /// Text wrapped to `max` wide, from `y` down; returns the height used.
    fn para(&mut self, x: f32, y: f32, size: f32, s: &str, col: Rgba, max: f32) -> f32 {
        let lh = size * 1.5;
        let mut line = String::new();
        let mut n = 0.0;
        for w in s.split(' ') {
            let try_ = if line.is_empty() {
                w.to_owned()
            } else {
                format!("{line} {w}")
            };
            if self.width(size, &try_, false) > max && !line.is_empty() {
                self.text(x, y + n * lh + lh / 2.0, size, &line, col, false);
                n += 1.0;
                line = w.into();
            } else {
                line = try_;
            }
        }
        if !line.is_empty() {
            self.text(x, y + n * lh + lh / 2.0, size, &line, col, false);
            n += 1.0;
        }
        n * lh
    }
    fn hov(&self, h: Hit) -> f32 {
        if self.v.hover == Some(h) {
            self.v.hov
        } else {
            0.0
        }
    }
    /// A flat Instrument surface: the accent fill rises deep to bright; hover
    /// lifts it and marks its corners.
    fn surface(&mut self, r: Rect, hover: f32, tint: (u32, f32)) {
        let (t, k) = (self.v.t, self.v.k);
        let d = (r.0 * k, r.1 * k, r.2 * k, r.3 * k);
        if tint.0 == t.accent {
            self.c.grad(
                d.0,
                d.1,
                d.2,
                d.3,
                (shade(t.deep, tint.1), shade(t.accent, tint.1)),
                false,
            );
            self.c.button(d, Rgba(0.0, 0.0, 0.0, 0.0), hover, None);
        } else {
            self.c.button(d, shade(tint.0, tint.1), hover, None);
        }
        if hover > 0.01 {
            let th = k.round().max(1.0);
            self.c.ticks(d, (8.0 * k).round(), th, shade(t.text, hover));
        }
    }
    /// A label in the kit's spaced capitals; returns its width.
    fn caps(&mut self, x: f32, cy: f32, size: f32, s: &str, col: Rgba) -> f32 {
        let k = self.v.k;
        self.c.caps(self.v.font, size * k, x * k, cy * k, s, col) / k
    }
    fn button(&mut self, r: Rect, label: &str, primary: bool, on: bool, h: Hit) {
        let t = self.v.t;
        let hv = if on { self.hov(h) } else { 0.0 };
        if primary && on {
            self.surface(r, hv, (t.accent, 0.9));
        } else if on {
            self.surface(r, hv, (t.text, aoskit::HOVER + 0.06 * hv));
        } else {
            self.rect(r, shade(t.text, 0.04));
        }
        let fg = match (primary, on) {
            (_, false) => shade(t.dim, 0.6),
            (true, _) => shade(0xffffff, 1.0),
            _ => shade(t.text, 1.0),
        };
        let w = self.width(15.0, label, true);
        self.text(
            r.0 + (r.2 - w) / 2.0,
            r.1 + r.3 / 2.0,
            15.0,
            label,
            fg,
            true,
        );
        if on {
            self.hits.push((r, h));
        }
    }
    /// A text field: its label above, the value (or dots), a caret when focused.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        val: &str,
        f: Field,
        secret: bool,
        hint: &str,
    ) {
        let (v, t) = (self.v, self.v.t);
        if !label.is_empty() {
            self.text(x, y + 8.0, 13.0, label, shade(t.dim, 1.0), false);
        }
        let r = (x, y + 20.0, w, 46.0);
        let focused = v.focus == Some(f);
        self.rect(
            r,
            shade(
                0xffffff,
                if focused { 0.075 } else { 0.045 } + 0.02 * self.hov(Hit::Field(f)),
            ),
        );
        // The focused field's underline: the accent gradient.
        if focused {
            self.grad(
                (r.0, r.1 + r.3 - 2.0, r.2, 2.0),
                shade(t.deep, 1.0),
                shade(t.accent, 1.0),
                false,
            );
        }
        let shown: String = if secret && !v.show_pass {
            "•".repeat(val.chars().count())
        } else {
            val.into()
        };
        let cy = r.1 + r.3 / 2.0;
        let tw = if shown.is_empty() {
            if !focused || !hint.is_empty() {
                self.text(x + 14.0, cy, 16.0, hint, shade(t.dim, 0.55), false);
            }
            0.0
        } else {
            let s = self.fit(16.0, &shown, w - 60.0, false);
            self.text(x + 14.0, cy, 16.0, &s, shade(t.text, 1.0), false)
        };
        if focused && v.caret {
            let cx = x + 14.0 + if shown.is_empty() { 0.0 } else { tw + 1.0 };
            self.rect((cx, cy - 11.0, 2.0, 22.0), shade(t.accent, 1.0));
        }
        self.hits.push((r, Hit::Field(f)));
    }
    /// The kit's OFF/ON toggle; the lit cell slides with `on` (0 to 1, sprung).
    fn switch(&mut self, x: f32, cy: f32, on: f32, enabled: bool) {
        let t = self.v.t;
        let (w, h) = (76.0, 26.0);
        let (y, half) = (cy - h / 2.0, w / 2.0);
        let a = on.clamp(0.0, 1.0);
        self.rect((x, y, w, h), shade(0xffffff, 0.06));
        let lit = (x + half * a, y, half, h);
        self.grad(lit, shade(t.deep, a), shade(t.accent, a), false);
        self.rect(lit, shade(t.dim, 0.18 * (1.0 - a)));
        for (i, l) in ["off", "on"].into_iter().enumerate() {
            let sel = if i == 1 { a } else { 1.0 - a };
            let col = match (enabled, i) {
                (false, _) => shade(t.dim, 0.5),
                (_, 1) => shade(mix(t.dim, 0xffffff, sel), 1.0),
                _ => shade(mix(t.dim, t.text, sel), 1.0),
            };
            let tw = caps_width(self.v.font, 11.0, l);
            self.caps(x + half * i as f32 + (half - tw) / 2.0, cy, 11.0, l, col);
        }
    }
    fn check(&mut self, x: f32, cy: f32, s: f32, col: Rgba) {
        self.line((x, cy), (x + s * 0.35, cy + s * 0.35), 1.4, col);
        self.line(
            (x + s * 0.35, cy + s * 0.35),
            (x + s, cy - s * 0.45),
            1.4,
            col,
        );
    }
}

/// The whole frame, over a background already in the buffer; the column
/// `shift` units to the right (a screen sliding in).
pub fn paint(c: &mut Canvas, v: &View, shift: f32) -> Out {
    let cw = (v.w - 96.0).min(760.0);
    let mut p = P {
        x0: (v.w - cw) / 2.0 + shift,
        cw,
        c,
        v,
        hits: Vec::new(),
    };
    header(&mut p);
    let rows = match v.screen {
        Screen::Welcome => welcome(&mut p),
        Screen::Network => network(&mut p),
        Screen::Region => region(&mut p),
        Screen::Disk => disk(&mut p),
        Screen::Account => account(&mut p),
        Screen::Modules => modules(&mut p),
        Screen::Review => review(&mut p),
        Screen::Installing => installing(&mut p),
        Screen::Done => done(&mut p),
    };
    Out { hits: p.hits, rows }
}

/// The wordmark and the step marks: a square per step, the current one a
/// gliding accent bar.
fn header(p: &mut P) {
    let (v, t) = (p.v, p.v.t);
    let y = 44.0;
    p.grad(
        (48.0, y - 9.0, 18.0, 18.0),
        shade(t.deep, 1.0),
        shade(t.accent, 1.0),
        true,
    );
    p.text(76.0, y, 17.0, "Agent OS", shade(t.text, 1.0), true);
    if matches!(v.screen, Screen::Installing | Screen::Done) {
        return;
    }
    let n = STEPS.len() as f32;
    let (gap, sz) = (22.0, 6.0);
    let x1 = v.w - 48.0;
    let x0 = x1 - (n - 1.0) * gap - sz;
    for i in 0..STEPS.len() {
        let x = x0 + i as f32 * gap;
        let done = (i as f32) < v.marker - 0.5;
        p.rect(
            (x, y - sz / 2.0, sz, sz),
            shade(
                if done { t.accent } else { t.text },
                if done { 0.8 } else { 0.18 },
            ),
        );
    }
    // The marker: a bar under the current step, stretched while it moves.
    let mx = x0 + v.marker * gap;
    let cur = STEPS.iter().position(|s| *s == v.screen).unwrap_or(0) as f32;
    let stretch = (cur - v.marker).abs() * gap;
    let bx = mx.min(x0 + cur * gap) - 3.0;
    p.grad(
        (bx, y - 5.0, sz + 6.0 + stretch, 10.0),
        shade(t.deep, 1.0),
        shade(t.accent, 1.0),
        false,
    );
    let i = cur as usize;
    let label = format!("{} of {}", i + 1, STEPS.len());
    let w = p.width(12.0, &label, false);
    p.text(x0 - 16.0 - w, y, 12.0, &label, shade(t.dim, 1.0), false);
}

/// Title and subtitle; returns where the content starts.
fn title(p: &mut P, title: &str, sub: &str) -> f32 {
    let t = p.v.t;
    let y = (p.v.h * 0.16).clamp(96.0, 150.0);
    p.text(p.x0, y, 38.0, title, shade(t.text, 1.0), true);
    let h = p.para(p.x0, y + 30.0, 16.0, sub, shade(t.fg, 1.0), p.cw);
    y + 30.0 + h + 28.0
}

/// Back and Continue at the bottom of the column.
fn footer(p: &mut P, next: &str, ok: bool, back: bool) {
    let y = p.v.h - 92.0;
    let (bw, bh) = (210.0, 50.0);
    if back {
        p.button((p.x0, y, 130.0, bh), "Back", false, true, Hit::Back);
    }
    p.button((p.x0 + p.cw - bw, y, bw, bh), next, true, ok, Hit::Next);
}

/// The space left above the footer from `y`.
fn room(p: &P, y: f32) -> f32 {
    p.v.h - 120.0 - y
}

fn welcome(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let y = title(
        p,
        "Welcome to Agent OS",
        "An Arch-based desktop made for AI agents and tuned for speed. Installing takes about 20 minutes and needs the internet. Here is what it found in this machine:",
    );
    let r = (p.x0, y, p.cw, v.m.facts.len() as f32 * 46.0 + 16.0);
    p.rect(r, shade(0xffffff, 0.035));
    for (i, (k, val)) in v.m.facts.iter().enumerate() {
        let cy = y + 8.0 + i as f32 * 46.0 + 23.0;
        p.text(p.x0 + 20.0, cy, 13.0, k, shade(t.dim, 1.0), false);
        let s = p.fit(15.0, val, p.cw - 180.0, false);
        p.text(p.x0 + 150.0, cy, 15.0, &s, shade(t.text, 1.0), false);
    }
    let yb = p.v.h - 92.0 + 25.0;
    let w = p.width(13.0, "Open a terminal instead", false);
    let hv = p.hov(Hit::Shell);
    p.text(
        p.x0,
        yb,
        13.0,
        "Open a terminal instead",
        shade(t.dim, 0.7 + 0.3 * hv),
        false,
    );
    p.hits.push(((p.x0, yb - 14.0, w, 28.0), Hit::Shell));
    footer(p, "Get started", true, false);
    0
}

fn signal(p: &mut P, x: f32, cy: f32, s: u8, col: u32) {
    for i in 0..4u8 {
        let h = 4.0 + 3.0 * i as f32;
        let lit = s as f32 >= 20.0 + 20.0 * i as f32;
        p.rect(
            (x + i as f32 * 5.0, cy + 7.0 - h, 3.0, h),
            shade(col, if lit { 1.0 } else { 0.25 }),
        );
    }
}

fn network(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let sub = match v.online {
        Some(how) => format!("Connected {how}. Agent OS downloads its packages during the install."),
        None => "Agent OS downloads its packages during the install. Plug in a cable or pick a Wi-Fi network.".into(),
    };
    let mut y = title(p, "Get online", &sub);
    if v.net.wifi.is_some() {
        let rows = ((room(p, y) - 70.0) / 52.0).max(1.0) as usize;
        for (i, n) in v.net.nets.iter().enumerate().take(rows) {
            let r = (p.x0, y, p.cw, 48.0);
            let h = Hit::Wifi(i);
            let sel = v.wifi == Some(i);
            if n.active {
                p.surface(r, p.hov(h), (t.accent, 0.75));
            } else if sel {
                p.rect(r, shade(0xffffff, 0.08));
            } else {
                p.rect(r, shade(0xffffff, 0.035 + 0.04 * p.hov(h)));
            }
            let fg = if n.active { 0xffffff } else { t.text };
            signal(p, p.x0 + 18.0, y + 24.0, n.signal, fg);
            let s = p.fit(15.0, &n.ssid, p.cw - 200.0, false);
            p.text(p.x0 + 52.0, y + 24.0, 15.0, &s, shade(fg, 1.0), n.active);
            let tag = if n.active {
                "Connected"
            } else if n.known {
                "Saved"
            } else if n.secure {
                "Secured"
            } else {
                "Open"
            };
            let w = p.width(12.0, tag, false);
            p.text(
                p.x0 + p.cw - 18.0 - w,
                y + 24.0,
                12.0,
                tag,
                shade(fg, 0.7),
                false,
            );
            p.hits.push((r, h));
            y += 52.0;
            if sel && n.secure && !n.known && !n.active {
                p.field(
                    p.x0,
                    y - 18.0,
                    p.cw - 140.0,
                    "",
                    v.wifi_pass,
                    Field::WifiPass,
                    true,
                    "Password",
                );
                p.button(
                    (p.x0 + p.cw - 128.0, y + 2.0, 128.0, 46.0),
                    "Join",
                    true,
                    true,
                    Hit::Join,
                );
                y += 60.0;
            }
        }
        if v.net.nets.is_empty() {
            p.text(
                p.x0,
                y + 12.0,
                14.0,
                "Looking for networks…",
                shade(t.dim, 1.0),
                false,
            );
        }
        let yb = p.v.h - 92.0 + 25.0;
        let w = p.width(13.0, "Scan again", false);
        let hv = p.hov(Hit::Rescan);
        p.text(
            p.x0 + 150.0,
            yb,
            13.0,
            "Scan again",
            shade(t.dim, 0.7 + 0.3 * hv),
            false,
        );
        p.hits
            .push(((p.x0 + 150.0, yb - 14.0, w, 28.0), Hit::Rescan));
    } else if v.online.is_none() {
        p.text(
            p.x0,
            y + 12.0,
            15.0,
            "No Wi-Fi adapter found: connect a network cable.",
            shade(t.dim, 1.0),
            false,
        );
    }
    if !v.note.is_empty() {
        let s = p.fit(13.0, v.note, p.cw, false);
        p.text(p.x0, p.v.h - 120.0, 13.0, &s, shade(t.red, 1.0), false);
    }
    footer(p, "Continue", v.online.is_some(), true);
    0
}

fn region(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let mut y = title(
        p,
        "Language, keyboard and time",
        "Pick each one: type to search the list.",
    );
    let lists = [&v.m.locales, &v.m.layouts, &v.m.zones];
    // Three tabs, each showing its current pick.
    let tw = (p.cw - 16.0) / 3.0;
    for (i, name) in TABS.iter().enumerate() {
        let r = (p.x0 + i as f32 * (tw + 8.0), y, tw, 62.0);
        let h = Hit::Tab(i);
        if v.tab == i {
            p.surface(r, p.hov(h), (t.accent, 0.85));
        } else {
            p.rect(r, shade(0xffffff, 0.04 + 0.04 * p.hov(h)));
        }
        let on = v.tab == i;
        p.text(
            r.0 + 16.0,
            y + 20.0,
            12.0,
            name,
            shade(
                if on { 0xffffff } else { t.dim },
                if on { 0.85 } else { 1.0 },
            ),
            false,
        );
        let s = p.fit(15.0, &lists[i][v.m.pick[i]].label, tw - 32.0, true);
        p.text(
            r.0 + 16.0,
            y + 42.0,
            15.0,
            &s,
            shade(if on { 0xffffff } else { t.text }, 1.0),
            true,
        );
        p.hits.push((r, h));
    }
    y += 78.0;
    let fw = if v.tab == 1 {
        (p.cw - 12.0) / 2.0
    } else {
        p.cw
    };
    p.field(
        p.x0,
        y - 20.0,
        fw,
        "",
        v.query,
        Field::Search,
        false,
        "Search",
    );
    if v.tab == 1 {
        p.field(
            p.x0 + fw + 12.0,
            y - 20.0,
            fw,
            "",
            v.kbtest,
            Field::KbTest,
            false,
            "Type here to test the layout",
        );
    }
    y += 58.0;
    let l = lists[v.tab];
    let rows = ((room(p, y) / ROW) as usize).max(1);
    for (n, &i) in v.items.iter().skip(v.top).take(rows).enumerate() {
        let r = (p.x0, y + n as f32 * ROW, p.cw, ROW - 2.0);
        let h = Hit::Pick(i);
        let chosen = v.m.pick[v.tab] == i;
        if chosen {
            p.rect(r, shade(0xffffff, 0.07));
            p.grad(
                (r.0, r.1, 3.0, r.3),
                shade(t.deep, 1.0),
                shade(t.accent, 1.0),
                true,
            );
        } else if p.hov(h) > 0.0 {
            p.rect(r, shade(0xffffff, 0.05 * p.hov(h)));
        }
        let s = p.fit(15.0, &l[i].label, p.cw - 180.0, chosen);
        p.text(
            r.0 + 18.0,
            r.1 + r.3 / 2.0,
            15.0,
            &s,
            shade(t.text, 1.0),
            chosen,
        );
        let w = p.width(12.0, &l[i].id, false);
        p.text(
            r.0 + r.2 - 18.0 - w,
            r.1 + r.3 / 2.0,
            12.0,
            &l[i].id,
            shade(t.dim, 0.8),
            false,
        );
        p.hits.push((r, h));
    }
    if v.items.is_empty() {
        p.text(
            p.x0,
            y + 20.0,
            14.0,
            "Nothing matches",
            shade(t.dim, 1.0),
            false,
        );
    } else if v.items.len() > rows {
        // Where the shown rows sit in the list.
        let span = rows as f32 * ROW;
        let hh = (span * rows as f32 / v.items.len() as f32).max(16.0);
        let yy = y + (span - hh) * v.top as f32 / (v.items.len() - rows) as f32;
        p.rect((p.x0 + p.cw + 8.0, yy, 3.0, hh), shade(t.text, 0.25));
    }
    footer(p, "Continue", true, true);
    rows
}

fn disk(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let mut y = title(
        p,
        "Where should it go?",
        "Agent OS takes the whole disk you pick. Everything on it now is erased.",
    );
    if v.m.disks.is_empty() {
        p.text(
            p.x0,
            y + 12.0,
            15.0,
            "No disk found to install on.",
            shade(t.red, 1.0),
            false,
        );
    }
    for (i, d) in v.m.disks.iter().enumerate() {
        let r = (p.x0, y, p.cw, 82.0);
        let h = Hit::Disk(i);
        let ok = v.m.disk_ok(i);
        let sel = v.m.disk == Some(i);
        if sel {
            p.surface(r, p.hov(h), (t.accent, 0.8));
        } else {
            p.rect(
                r,
                shade(0xffffff, 0.035 + if ok { 0.04 * p.hov(h) } else { 0.0 }),
            );
        }
        let fg = if sel {
            0xffffff
        } else if ok {
            t.text
        } else {
            t.dim
        };
        // A drive: a square with a status light.
        p.rect((r.0 + 22.0, y + 25.0, 32.0, 32.0), shade(fg, 0.16));
        p.rect(
            (r.0 + 44.0, y + 47.0, 5.0, 5.0),
            shade(
                if sel { 0xffffff } else { t.accent },
                if ok { 1.0 } else { 0.3 },
            ),
        );
        let name = if d.model.is_empty() {
            d.dev.clone()
        } else {
            d.model.clone()
        };
        let s = p.fit(17.0, &name, p.cw - 260.0, true);
        p.text(r.0 + 76.0, y + 28.0, 17.0, &s, shade(fg, 1.0), true);
        let sub = format!("{} · {} · {}", d.kind, d.dev, d.holds);
        let s = p.fit(13.0, &sub, p.cw - 220.0, false);
        p.text(r.0 + 76.0, y + 54.0, 13.0, &s, shade(fg, 0.72), false);
        let sz = size(d.size);
        let w = p.width(20.0, &sz, true);
        p.text(
            r.0 + r.2 - 24.0 - w,
            y + 30.0,
            20.0,
            &sz,
            shade(fg, 1.0),
            true,
        );
        if !ok {
            let m = "Too small: 30 GB minimum";
            let w = p.width(12.0, m, false);
            p.text(
                r.0 + r.2 - 24.0 - w,
                y + 56.0,
                12.0,
                m,
                shade(t.yellow, 1.0),
                false,
            );
        } else if sel {
            p.check(r.0 + r.2 - 40.0, y + 58.0, 14.0, shade(0xffffff, 1.0));
            p.hits.push((r, h));
        } else {
            p.hits.push((r, h));
        }
        y += 92.0;
    }
    footer(p, "Continue", v.m.disk.is_some(), true);
    0
}

fn account(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let mut y = title(
        p,
        "Who's using it?",
        "Your account. Its password also unlocks the screen and admin tasks.",
    );
    let half = (p.cw - 16.0) / 2.0;
    p.field(
        p.x0,
        y,
        half,
        "User name",
        &v.m.user,
        Field::User,
        false,
        "",
    );
    p.field(
        p.x0 + half + 16.0,
        y,
        half,
        "Computer name",
        &v.m.host,
        Field::Host,
        false,
        "",
    );
    y += 92.0;
    p.field(p.x0, y, half, "Password", &v.m.pass, Field::Pass, true, "");
    p.field(
        p.x0 + half + 16.0,
        y,
        half,
        "Confirm password",
        &v.m.pass2,
        Field::Pass2,
        true,
        "",
    );
    // Show or hide what's typed.
    let label = if v.show_pass { "Hide" } else { "Show" };
    let w = p.width(12.0, label, false);
    let (bx, by) = (p.x0 + half - 14.0 - w, y + 43.0);
    p.text(
        bx,
        by,
        12.0,
        label,
        shade(t.accent, 0.75 + 0.25 * p.hov(Hit::ShowPass)),
        false,
    );
    p.hits
        .push(((bx - 8.0, by - 14.0, w + 16.0, 28.0), Hit::ShowPass));
    y += 78.0;
    // Strength: four segments.
    let s = v.m.strength();
    let sw = (half - 12.0) / 4.0;
    for i in 0..4u8 {
        let col = match s {
            1 => t.red,
            2 => t.yellow,
            _ => t.accent,
        };
        let a = if i < s { 1.0 } else { 0.12 };
        p.rect(
            (p.x0 + i as f32 * (sw + 4.0), y, sw, 4.0),
            shade(if i < s { col } else { t.text }, a),
        );
    }
    let word = ["", "Weak", "Fair", "Good", "Strong"][s as usize];
    p.text(p.x0, y + 20.0, 12.0, word, shade(t.dim, 1.0), false);
    let problem = v.m.account_problem();
    let touched = !v.m.user.is_empty() || !v.m.pass.is_empty();
    if let Some(e) = problem.filter(|_| touched) {
        p.text(
            p.x0 + half + 16.0,
            y + 8.0,
            13.0,
            e,
            shade(t.dim, 1.0),
            false,
        );
    }
    footer(p, "Continue", problem.is_none(), true);
    0
}

fn modules(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let mut y = title(
        p,
        "Pick your modules",
        "Optional features. Turn them on or off any time later in Settings.",
    );
    let n = v.m.modules.len();
    let gap = ((room(p, y) - 70.0) / n.max(1) as f32).clamp(44.0, 62.0);
    for (i, m) in v.m.modules.iter().enumerate() {
        let h = Hit::Module(i);
        let r = (p.x0, y, p.cw, gap - 6.0);
        p.rect(r, shade(0xffffff, 0.03 + 0.04 * p.hov(h)));
        let cy = y + r.3 / 2.0;
        p.text(
            p.x0 + 18.0,
            cy - 9.0,
            15.0,
            &m.name,
            shade(t.text, 1.0),
            true,
        );
        let s = p.fit(13.0, &m.about, p.cw - 110.0, false);
        p.text(p.x0 + 18.0, cy + 11.0, 13.0, &s, shade(t.dim, 1.0), false);
        p.switch(
            p.x0 + p.cw - 64.0,
            cy,
            v.knobs.get(i).copied().unwrap_or(0.0),
            true,
        );
        p.hits.push((r, h));
        y += gap;
    }
    y += 8.0;
    let r = (p.x0, y, p.cw, 56.0);
    let cy = y + 28.0;
    let efi = v.m.efi;
    p.rect(r, shade(0xffffff, 0.03 + 0.04 * p.hov(Hit::Snapshots)));
    p.text(
        p.x0 + 18.0,
        cy - 9.0,
        15.0,
        "Snapshots and boot rollback",
        shade(t.text, if efi { 1.0 } else { 0.5 }),
        true,
    );
    let about = if efi {
        "A snapshot before every update; boot an older one from the menu if something breaks"
    } else {
        "Needs UEFI: this machine started in BIOS mode"
    };
    let s = p.fit(13.0, about, p.cw - 110.0, false);
    p.text(p.x0 + 18.0, cy + 11.0, 13.0, &s, shade(t.dim, 1.0), false);
    p.switch(
        p.x0 + p.cw - 64.0,
        cy,
        v.knobs.get(n).copied().unwrap_or(0.0),
        efi,
    );
    if efi {
        p.hits.push((r, Hit::Snapshots));
    }
    footer(p, "Continue", true, true);
    0
}

fn review(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let m = v.m;
    let mut y = title(
        p,
        "Ready to install",
        "Check your choices. Nothing changes until you hold the button.",
    );
    let d = m.disk.and_then(|i| m.disks.get(i));
    let on: Vec<&str> = m
        .modules
        .iter()
        .filter(|x| x.on)
        .map(|x| x.name.as_str())
        .collect();
    let rows: [(&str, String, Screen); 6] = [
        (
            "Disk",
            d.map(|d| {
                format!(
                    "{} {} ({}): erased",
                    if d.model.is_empty() { &d.dev } else { &d.model },
                    size(d.size),
                    d.dev
                )
            })
            .unwrap_or_default(),
            Screen::Disk,
        ),
        (
            "Account",
            format!("{} on {}", m.user, m.host),
            Screen::Account,
        ),
        (
            "Language",
            m.locales[m.pick[0]].label.clone(),
            Screen::Region,
        ),
        (
            "Keyboard · time",
            format!(
                "{} · {}",
                m.layouts[m.pick[1]].label, m.zones[m.pick[2]].label
            ),
            Screen::Region,
        ),
        (
            "Modules",
            if on.is_empty() {
                "None".into()
            } else {
                on.join(", ")
            },
            Screen::Modules,
        ),
        (
            "Snapshots",
            if m.snapshots { "On" } else { "Off" }.into(),
            Screen::Modules,
        ),
    ];
    let rh = ((room(p, y) - 20.0) / 6.0).clamp(40.0, 54.0);
    for (i, (k, val, s)) in rows.iter().enumerate() {
        let h = Hit::Change(*s);
        let r = (p.x0, y, p.cw, rh - 4.0);
        p.rect(r, shade(0xffffff, 0.03 + 0.03 * p.hov(h)));
        let cy = y + r.3 / 2.0;
        p.text(p.x0 + 18.0, cy, 13.0, k, shade(t.dim, 1.0), false);
        let col = if i == 0 { t.yellow } else { t.text };
        let sv = p.fit(15.0, val, p.cw - 260.0, false);
        p.text(p.x0 + 170.0, cy, 15.0, &sv, shade(col, 1.0), false);
        let w = p.width(12.0, "Change", false);
        p.text(
            p.x0 + p.cw - 18.0 - w,
            cy,
            12.0,
            "Change",
            shade(t.accent, 0.5 + 0.5 * p.hov(h)),
            false,
        );
        p.hits.push((r, h));
        y += rh;
    }
    // Hold to install: the fill runs across the button while it is held.
    let (bw, bh) = (300.0, 50.0);
    let r = (p.x0 + p.cw - bw, p.v.h - 92.0, bw, bh);
    p.surface(
        r,
        p.hov(Hit::Install),
        (t.text, aoskit::HOVER + 0.05 * p.hov(Hit::Install)),
    );
    if v.hold > 0.0 {
        p.grad(
            (r.0, r.1, r.2 * v.hold.min(1.0), r.3),
            shade(t.deep, 0.9),
            shade(t.accent, 0.95),
            false,
        );
    }
    let label = if v.hold > 0.0 {
        "Keep holding…"
    } else {
        "Hold to erase and install"
    };
    let w = p.width(15.0, label, true);
    p.text(
        r.0 + (bw - w) / 2.0,
        r.1 + bh / 2.0,
        15.0,
        label,
        shade(0xffffff, 1.0),
        true,
    );
    p.hits.push((r, Hit::Install));
    p.button(
        (p.x0, p.v.h - 92.0, 130.0, 50.0),
        "Back",
        false,
        true,
        Hit::Back,
    );
    0
}

fn installing(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let what = match &v.m.run {
        Run::Going(_, w) => w.as_str(),
        _ => "",
    };
    let y = (p.v.h * 0.2).clamp(110.0, 180.0);
    p.text(
        p.x0,
        y,
        38.0,
        "Installing Agent OS",
        shade(t.text, 1.0),
        true,
    );
    let pct = format!("{:.0}%", v.progress);
    p.text(p.x0, y + 92.0, 76.0, &pct, shade(t.text, 1.0), true);
    let s = p.fit(17.0, what, p.cw, false);
    p.text(p.x0, y + 160.0, 17.0, &s, shade(t.fg, 1.0), false);
    // The kit's segmented meter, deep to bright, and an agent's working trace
    // beating beside it while the install runs.
    let (by, bh, k) = (y + 186.0, 14.0, v.k);
    let tw = 64.0;
    p.c.meter(
        (p.x0 * k, by * k, (p.cw - tw - 16.0) * k, bh * k),
        v.progress / 100.0,
        (shade(t.deep, 1.0), shade(t.accent, 1.0)),
        shade(0xffffff, 0.07),
        false,
        (6.0 * k).round(),
        (3.0 * k).round(),
    );
    p.c.trace(
        ((p.x0 + p.cw - tw) * k, by * k, tw * k, bh * k),
        aoskit::Trace::Run,
        v.time,
        (1.5 * k).max(1.0),
        shade(t.accent, 1.0),
    );
    let el = format!("{} min", v.elapsed / 60);
    let w = p.width(13.0, &el, false);
    p.text(
        p.x0 + p.cw - w,
        y + 160.0,
        13.0,
        &el,
        shade(t.dim, 1.0),
        false,
    );
    let ty = by + 48.0;
    if v.details {
        let lines = ((room(p, ty) - 30.0) / 20.0).max(1.0) as usize;
        let start = v.log.len().saturating_sub(lines);
        for (i, l) in v.log[start..].iter().enumerate() {
            let s = p.fit(12.0, l, p.cw, false);
            p.text(
                p.x0,
                ty + i as f32 * 20.0 + 10.0,
                12.0,
                &s,
                shade(t.dim, 0.9),
                false,
            );
        }
    } else {
        // A tip, changing every 9 seconds, fading through.
        let k = (v.time / 9.0) as usize % TIPS.len();
        let f = (v.time % 9.0).min(9.0 - v.time % 9.0).min(0.6) / 0.6;
        let r = (p.x0, ty, p.cw, 96.0);
        p.rect(r, shade(0xffffff, 0.035));
        p.grad(
            (r.0, r.1, 3.0, r.3),
            shade(t.deep, f),
            shade(t.accent, f),
            true,
        );
        p.text(
            p.x0 + 24.0,
            ty + 32.0,
            16.0,
            TIPS[k].0,
            shade(t.text, f),
            true,
        );
        p.para(
            p.x0 + 24.0,
            ty + 50.0,
            14.0,
            TIPS[k].1,
            shade(t.fg, f),
            p.cw - 48.0,
        );
    }
    let yb = p.v.h - 92.0 + 25.0;
    let label = if v.details {
        "Hide details"
    } else {
        "Show details"
    };
    let w = p.width(13.0, label, false);
    p.text(
        p.x0,
        yb,
        13.0,
        label,
        shade(t.dim, 0.7 + 0.3 * p.hov(Hit::Details)),
        false,
    );
    p.hits.push(((p.x0, yb - 14.0, w, 28.0), Hit::Details));
    0
}

fn done(p: &mut P) -> usize {
    let (v, t) = (p.v, p.v.t);
    let y = (p.v.h * 0.3).clamp(170.0, 260.0);
    match &v.m.run {
        Run::Failed(e) => {
            p.text(
                p.x0,
                y,
                38.0,
                "The install didn't finish",
                shade(t.text, 1.0),
                true,
            );
            let h = p.para(p.x0, y + 30.0, 16.0, e, shade(t.red, 1.0), p.cw);
            let ly = y + 50.0 + h;
            let lines = ((room(p, ly) - 10.0) / 20.0).max(1.0) as usize;
            let start = v.log.len().saturating_sub(lines);
            for (i, l) in v.log[start..].iter().enumerate() {
                let s = p.fit(12.0, l, p.cw, false);
                p.text(
                    p.x0,
                    ly + i as f32 * 20.0 + 10.0,
                    12.0,
                    &s,
                    shade(t.dim, 0.9),
                    false,
                );
            }
            let yb = p.v.h - 92.0;
            p.button(
                (p.x0, yb, 190.0, 50.0),
                "Open a terminal",
                false,
                true,
                Hit::Shell,
            );
            p.button(
                (p.x0 + p.cw - 210.0, yb, 210.0, 50.0),
                "Try again",
                true,
                true,
                Hit::Retry,
            );
        }
        _ => {
            // A check that draws itself in.
            let a = (v.time * 1.6).min(1.0);
            let (cx, cy) = (p.x0 + 4.0, y - 70.0);
            p.grad(
                (cx, cy - 26.0, 52.0, 52.0),
                shade(t.deep, a),
                shade(t.accent, a),
                true,
            );
            p.check(cx + 13.0, cy, 26.0 * a, shade(0xffffff, a));
            p.text(
                p.x0,
                y,
                38.0,
                "Agent OS is installed",
                shade(t.text, 1.0),
                true,
            );
            let sub = format!(
                "Remove the installer USB stick, then restart. Log in as {} with the password you chose; Super+H shows every keybind.",
                v.m.user
            );
            let h = p.para(p.x0, y + 30.0, 16.0, &sub, shade(t.fg, 1.0), p.cw);
            // Anti-cheat needs Secure Boot keys set in the firmware, which no
            // installer can do: say where that step lives.
            if v.m.modules.iter().any(|m| m.on && m.name == "gaming") {
                p.para(
                    p.x0,
                    y + 40.0 + h,
                    14.0,
                    "Games with kernel anti-cheat need one more step after first boot: run scripts/secureboot (see docs/gaming.md).",
                    shade(t.dim, 1.0),
                    p.cw,
                );
            }
            let (bw, bh) = (210.0, 50.0);
            p.button(
                (p.x0 + p.cw - bw, p.v.h - 92.0, bw, bh),
                "Restart now",
                true,
                true,
                Hit::Restart,
            );
        }
    }
    0
}
