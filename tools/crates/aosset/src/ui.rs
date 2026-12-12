//! Layout, painting and hit testing, in layout units (times `scale` when
//! drawn). A rail of sections on the left; the open section fills the rest
//! and scrolls when it is taller than the window. The first-run setup
//! (`aosset welcome`) shows a few sections as numbered steps instead, with
//! Back, Next and Skip under them.

use ab_glyph::FontVec;
use aosset::{
    Act, a11y, backup, companion, display, display::Monitor, host::Module, net, night, power,
    themes, update,
};

use crate::draw::{Canvas, Rgba, caps_width, text_width};
use crate::theme::Theme;

const PAD: f32 = 18.0;
const RAIL: f32 = 150.0;
/// The narrowest layout.
pub const W: f32 = 620.0;
const ROW: f32 = 44.0;
/// The first-run setup's button strip.
const FOOT: f32 = 60.0;

/// The first-run setup's steps (aosset::welcome), in order.
pub const STEPS: [Sec; 6] = [
    Sec::Network,
    Sec::Agent,
    Sec::Modules,
    Sec::Theme,
    Sec::Companion,
    Sec::Backups,
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sec {
    Display,
    Sound,
    Network,
    Power,
    Theme,
    Accessibility,
    Session,
    Backups,
    Updates,
    Companion,
    Agent,
    Modules,
}

pub const SECS: [Sec; 12] = [
    Sec::Display,
    Sec::Sound,
    Sec::Network,
    Sec::Power,
    Sec::Theme,
    Sec::Accessibility,
    Sec::Session,
    Sec::Backups,
    Sec::Updates,
    Sec::Companion,
    Sec::Agent,
    Sec::Modules,
];

impl Sec {
    fn name(self) -> &'static str {
        match self {
            Sec::Display => "Display",
            Sec::Sound => "Sound",
            Sec::Network => "Network",
            Sec::Power => "Power",
            Sec::Theme => "Theme",
            Sec::Accessibility => "Accessibility",
            Sec::Session => "Session",
            Sec::Backups => "Backups",
            Sec::Updates => "Updates",
            Sec::Companion => "Companion",
            Sec::Agent => "Agent",
            Sec::Modules => "Modules",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Tab(Sec),
    Do(Act),
    /// A slider, set by where it is pressed and dragged.
    Slide(Slide),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slide {
    /// A monitor's brightness.
    Bright(usize),
    /// Night light warmth.
    Warm,
}

impl Slide {
    /// What setting the slider to `f` (0 to 1, left to right) asks for.
    pub fn act(self, f: f32) -> Act {
        let f = f.clamp(0.0, 1.0);
        match self {
            Slide::Bright(m) => Act::Bright(m, (f * 100.0).round() as u8),
            // Warmer to the right, in steps of 100 K.
            Slide::Warm => {
                let (lo, hi) = night::WARM;
                let k = f32::from(hi) - f * f32::from(hi - lo);
                Act::Warm(((k / 100.0).round() * 100.0) as u16)
            }
        }
    }
}

pub type Rect = (f32, f32, f32, f32);

/// The control at (x, y): the last drawn wins, so the setup's footer beats the
/// section scrolled under it.
pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .rev()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

/// Everything a frame shows.
pub struct View<'a> {
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    /// Layout size (width at least `W`).
    pub w: f32,
    pub h: f32,
    pub hover: Option<Hit>,
    pub sec: Sec,
    pub scroll: f32,
    pub mons: &'a [Monitor],
    /// Output and microphone: choices and the one in use; None without sound.
    pub sound: Option<[(Vec<String>, usize); 2]>,
    pub net: &'a net::State,
    pub busy: bool,
    pub themes: &'a [themes::Theme],
    pub current: &'a str,
    pub auto: bool,
    pub wall: bool,
    /// Installed agents (id, label, command) and the id of the one in use.
    pub agents: &'a [(String, String, String)],
    pub agent: &'a str,
    /// The first-run setup is showing.
    pub welcome: bool,
    /// Agents that come as modules (catalog index, label), and the one picked.
    pub picks: &'a [(usize, String)],
    pub picked: Option<usize>,
    pub catalog: &'a [Module],
    pub on: &'a [String],
    pub applied: &'a [String],
    /// Detected hardware: layer, what was found.
    pub hw: &'a [(String, String)],
    /// Modules or hardware the installer has yet to apply.
    pub pending: bool,
    pub session: (bool, usize),
    pub cards: bool,
    pub backup: &'a backup::Status,
    pub update: &'a update::Status,
    pub devices: &'a [companion::Device],
    pub night: night::Night,
    pub power: power::Power,
    pub a11y: a11y::A11y,
    /// The slider being dragged.
    pub drag: Option<Slide>,
    /// Seconds since the epoch, for "3 h ago".
    pub now: u64,
    pub status: &'a str,
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
    hits: Vec<(Rect, Hit)>,
    /// Left and right edges of the section column.
    x0: f32,
    x1: f32,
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
    fn width(&self, size: f32, s: &str) -> f32 {
        text_width(self.v.font, size, s)
    }
    /// Shorten `s` with an ellipsis to fit `max`.
    fn fit(&self, size: f32, s: &str, max: f32) -> String {
        if self.width(size, s) <= max {
            return s.into();
        }
        let mut out: String = s.into();
        while out.pop().is_some() {
            let o = out.trim_end().to_owned() + "…";
            if self.width(size, &o) <= max {
                return o;
            }
        }
        out
    }
    /// The kit's flat button: `tint` (colour, alpha), ticked under the pointer.
    fn slab(&mut self, r: Rect, hover: bool, tint: (u32, f32)) {
        let s = self.v.scale;
        let r = (r.0 * s, r.1 * s, r.2 * s, r.3 * s);
        self.c.slab(r, tint, hover, self.v.t);
    }
    fn hovered(&self, h: Hit) -> bool {
        self.v.hover == Some(h)
    }
    /// A chip at (x, cy) wide enough for `label`; returns its width.
    fn chip(&mut self, x: f32, cy: f32, label: &str, on: bool, h: Hit) -> f32 {
        let t = self.v.t;
        let w = caps_width(self.v.font, 10.0, label) + 24.0;
        let r = (x, cy - 14.0, w, 28.0);
        let hov = self.hovered(h);
        if on {
            self.slab(r, hov, (t.accent, 1.0));
        } else if hov {
            self.slab(r, true, (t.text, aoskit::SELECTED));
        }
        let fg = if on {
            t.bg
        } else if hov {
            t.text
        } else {
            t.fg
        };
        self.caps(10.0, x + 12.0, cy, label, fg, false);
        self.hits.push((r, h));
        w
    }
    /// Spaced capitals at (x, cy), or ending at x when `right`; returns the width.
    fn caps(&mut self, size: f32, x: f32, cy: f32, s: &str, col: u32, right: bool) -> f32 {
        let (k, f) = (self.v.scale, self.v.font);
        let w = caps_width(f, size, s);
        let x = if right { x - w } else { x };
        self.c
            .caps(f, size * k, x * k, cy * k, s, Rgba::hex(col, 1.0));
        w
    }
    /// A titled line with the kit's OFF/ON toggle; a press asks `mk(!on)`.
    fn switch(&mut self, y: &mut f32, title: &str, sub: &str, on: bool, mk: impl Fn(bool) -> Hit) {
        self.row(y, title, sub, false, mk(!on), "", false, Some(on));
    }
    /// A label, then chips that wrap to the column's width.
    fn chips(
        &mut self,
        y: &mut f32,
        label: &str,
        items: &[String],
        on: usize,
        mk: impl Fn(usize) -> Hit,
    ) {
        self.label(y, label);
        let mut x = self.x0;
        for (i, s) in items.iter().enumerate() {
            let w = caps_width(self.v.font, 10.0, s) + 24.0;
            if x + w > self.x1 && x > self.x0 {
                x = self.x0;
                *y += 32.0;
            }
            x += self.chip(x, *y + 14.0, s, i == on, mk(i)) + 4.0;
        }
        *y += 28.0 + 14.0;
    }
    fn label(&mut self, y: &mut f32, s: &str) {
        let t = self.v.t;
        self.caps(10.0, self.x0, *y + 8.0, s, t.dim, false);
        *y += 22.0;
    }
    fn note(&mut self, y: &mut f32, s: &str, col: u32) {
        let s = self.fit(12.0, s, self.x1 - self.x0);
        self.text(self.x0, *y + 10.0, 12.0, &s, col);
        *y += 26.0;
    }
    /// A full-width row: a title and a line under it, an accent wash and marker
    /// when chosen, and on the right an OFF/ON `toggle` or an action that shows
    /// while the row is hovered or `always`.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        y: &mut f32,
        title: &str,
        sub: &str,
        chosen: bool,
        h: Hit,
        act: &str,
        always: bool,
        toggle: Option<bool>,
    ) {
        let (v, t) = (self.v, self.v.t);
        let r = (self.x0 - 10.0, *y, self.x1 - self.x0 + 20.0, ROW);
        let hov = self.hovered(h);
        if hov {
            self.rect(r, Rgba::hex(t.text, aoskit::HOVER * 0.6));
        }
        if chosen {
            self.rect(r, Rgba::hex(t.accent, 0.14));
            self.rect((r.0, r.1, 2.0, r.3), Rgba::hex(t.accent, 1.0));
        }
        let cy = *y + ROW / 2.0;
        let mut right = self.x1;
        if let Some(on) = toggle {
            let k = v.scale;
            let sw = (right - 64.0, cy - 10.0, 64.0, 20.0);
            let off = Rgba::hex(if hov { t.text } else { t.dim }, 1.0);
            self.c.toggle(
                v.font,
                (sw.0 * k, sw.1 * k, sw.2 * k, sw.3 * k),
                on,
                Rgba::hex(t.text, 0.07),
                Rgba::hex(t.accent, 1.0),
                Rgba::hex(t.bg, 1.0),
                off,
            );
            right -= 64.0 + 12.0;
        } else if !act.is_empty() && (hov || always) {
            let w = self.caps(
                10.0,
                right,
                cy,
                act,
                if hov { t.text } else { t.accent },
                true,
            );
            right -= w + 12.0;
        }
        let max = right - self.x0;
        let title = self.fit(13.0, title, max);
        let one = sub.is_empty();
        self.text(
            self.x0,
            if one { cy } else { cy - 8.0 },
            13.0,
            &title,
            if chosen { t.text } else { t.fg },
        );
        if !one {
            let sub = self.fit(11.0, sub, max);
            self.text(
                self.x0,
                cy + 9.0,
                11.0,
                &sub,
                if chosen { t.accent } else { t.dim },
            );
        }
        self.hits.push((r, h));
        *y += ROW;
    }

    /// A label with its value on the right, and a full-width segmented meter under
    /// it lit to `f`, with a hairline knob at the value (thicker on hover and drag).
    fn slider(&mut self, y: &mut f32, label: &str, value: &str, f: f32, s: Slide) {
        let (v, t) = (self.v, self.v.t);
        self.label(y, label);
        let w = self.width(11.0, value);
        self.text(self.x1 - w, *y - 14.0, 11.0, value, t.text);
        let k = v.scale;
        let bar = (
            self.x0 * k,
            (*y + 4.0) * k,
            (self.x1 - self.x0) * k,
            10.0 * k,
        );
        let ab = (Rgba::hex(t.deep, 1.0), Rgba::hex(t.accent, 1.0));
        let f = f.clamp(0.0, 1.0);
        self.c
            .meter(bar, f, ab, Rgba::hex(t.text, 0.1), false, 3.0 * k, 2.0 * k);
        let press = if v.drag == Some(s) {
            1.0
        } else if self.hovered(Hit::Slide(s)) {
            0.5
        } else {
            0.0
        };
        let at = bar.0 + bar.2 * f;
        self.c
            .knob(bar, at, false, press, k, Rgba::hex(t.text, 1.0));
        let bar = (self.x0, *y + 4.0, self.x1 - self.x0, 10.0);
        self.hits
            .push(((bar.0, *y - 4.0, bar.2, 26.0), Hit::Slide(s)));
        *y += 18.0 + 14.0;
    }

    fn display(&mut self, y: &mut f32) {
        let v = self.v;
        let n = v.night;
        self.chips(
            y,
            "Night light",
            &night::MODES.map(String::from),
            n.mode,
            |i| Hit::Do(Act::Night(i)),
        );
        if n.mode > 0 {
            let (lo, hi) = night::WARM;
            self.slider(
                y,
                "Warmth",
                &format!("{} K", n.kelvin),
                f32::from(hi - n.kelvin) / f32::from(hi - lo),
                Slide::Warm,
            );
        }
        *y += 10.0;
        if v.mons.is_empty() {
            self.note(y, "Hyprland reports no monitors.", v.t.dim);
        }
        for (m, mon) in v.mons.iter().enumerate() {
            let head = format!("{}  {}", mon.name, mon.about);
            let head = self.fit(13.0, &head, self.x1 - self.x0);
            self.text(self.x0, *y + 10.0, 13.0, &head, v.t.text);
            *y += 30.0;
            match mon.bright {
                Some(b) => self.slider(
                    y,
                    "Brightness",
                    &format!("{b}%"),
                    f32::from(b) / 100.0,
                    Slide::Bright(m),
                ),
                None => {
                    self.label(y, "Brightness");
                    self.note(
                        y,
                        "Not reachable: turn on DDC/CI in the monitor's own menu.",
                        v.t.dim,
                    );
                }
            }
            let res: Vec<String> = mon
                .modes
                .iter()
                .take(8)
                .map(|(r, _)| r.replace('x', " × "))
                .collect();
            let ri = mon
                .modes
                .iter()
                .position(|(r, _)| *r == mon.res)
                .unwrap_or(usize::MAX);
            self.chips(y, "Resolution", &res, ri, |i| Hit::Do(Act::Res(m, i)));
            if let Some((_, rates)) = mon.modes.get(ri) {
                let hz: Vec<String> = rates
                    .iter()
                    .map(|r| format!("{} Hz", aosset::display::hz(*r)))
                    .collect();
                let on = rates
                    .iter()
                    .position(|r| (r - mon.hz).abs() < 0.5)
                    .unwrap_or(usize::MAX);
                self.chips(y, "Refresh rate", &hz, on, |i| Hit::Do(Act::Rate(m, i)));
            }
            let sc: Vec<String> = aosset::display::SCALES
                .iter()
                .map(|s| aosset::display::scale(*s))
                .collect();
            let on = aosset::display::SCALES
                .iter()
                .position(|s| (s - mon.scale).abs() < 0.01)
                .unwrap_or(usize::MAX);
            self.chips(y, "Scale", &sc, on, |i| Hit::Do(Act::Scale(m, i)));
            if mon.vrr_ok {
                self.chips(
                    y,
                    "Adaptive sync",
                    &display::VRR.map(String::from),
                    mon.vrr,
                    |i| Hit::Do(Act::Vrr(m, i)),
                );
            }
            if mon.hdr_ok {
                self.switch(y, "HDR", "", mon.hdr, |b| Hit::Do(Act::Hdr(m, b)));
            }
            *y += 6.0;
        }
    }

    fn sound(&mut self, y: &mut f32) {
        let v = self.v;
        let Some(s) = &v.sound else {
            self.note(y, "The sound server is not running.", v.t.dim);
            return;
        };
        for (k, (label, slot)) in [
            ("Output", aosset::sound::OUT),
            ("Microphone", aosset::sound::MIC),
        ]
        .into_iter()
        .enumerate()
        {
            self.label(y, label);
            let (list, on) = &s[k];
            for (i, d) in list.iter().enumerate() {
                self.row(
                    y,
                    d,
                    "",
                    i == *on,
                    Hit::Do(Act::Dev(slot, i)),
                    "Use",
                    false,
                    None,
                );
            }
            *y += 12.0;
        }
        let r = (self.x0 - 10.0, *y, self.x1 - self.x0 + 20.0, 34.0);
        if self.hovered(Hit::Do(Act::Mixer)) {
            self.slab(r, true, (v.t.text, aoskit::HOVER));
        }
        self.text(
            self.x0,
            *y + 17.0,
            12.0,
            "Open the mixer for levels, apps and more devices",
            v.t.accent,
        );
        self.hits.push((r, Hit::Do(Act::Mixer)));
        *y += 34.0;
    }

    fn network(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let Some(on) = v.net.wifi else {
            self.note(y, "NetworkManager is not running.", t.dim);
            return;
        };
        if let Some(w) = &v.net.wired {
            self.row(
                y,
                "Wired",
                &format!("Connected · {w}"),
                true,
                Hit::Tab(Sec::Network),
                "",
                false,
                None,
            );
            *y += 8.0;
        }
        self.switch(y, "Wi-Fi", "", on, |b| Hit::Do(Act::Wifi(b)));
        if !on {
            return;
        }
        if v.net.nets.is_empty() {
            self.note(
                y,
                if v.busy {
                    "Searching…"
                } else {
                    "No networks nearby."
                },
                t.dim,
            );
        }
        for (i, n) in v.net.nets.iter().take(12).enumerate() {
            let mut sub = String::new();
            if n.active {
                sub += "Connected · ";
            } else if n.known {
                sub += "Saved · ";
            }
            sub += if n.secure { "Secured" } else { "Open" };
            sub += &format!(" · {}%", n.signal);
            let act = if n.active {
                "Disconnect"
            } else if n.known || !n.secure {
                "Connect"
            } else {
                "Join…"
            };
            self.row(
                y,
                &n.ssid,
                &sub,
                n.active,
                Hit::Do(Act::Net(i)),
                act,
                n.active,
                None,
            );
        }
    }

    fn theme(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let light = v.themes.iter().any(|x| x.name == v.current && x.light);
        self.chips(
            y,
            "Mode",
            &["Light".into(), "Dark".into()],
            !light as usize,
            |i| Hit::Do(Act::Mode(i == 0)),
        );
        self.switch(y, "Light by day, dark by night", "", v.auto, |b| {
            Hit::Do(Act::Auto(b))
        });
        self.chips(
            y,
            "Wallpaper",
            &["Depth".into(), "Keybinds".into()],
            v.wall as usize,
            |i| Hit::Do(Act::Wall(i == 1)),
        );
        self.label(y, "Themes");
        // Two columns of swatches, each the theme's own background and accent.
        let cw = ((self.x1 - self.x0) - 8.0) / 2.0;
        for (i, th) in v.themes.iter().enumerate() {
            let (x, ry) = (
                self.x0 + (i % 2) as f32 * (cw + 8.0),
                *y + (i / 2) as f32 * 52.0,
            );
            let r = (x, ry, cw, 44.0);
            let h = Hit::Do(Act::Theme(i));
            self.rect(r, Rgba::hex(th.bg, 1.0));
            let s = v.scale;
            self.c.grad(
                x * s,
                (ry + 40.0) * s,
                cw * s,
                4.0 * s,
                (
                    Rgba::hex(aoskit::deep(th.accent), 1.0),
                    Rgba::hex(th.accent, 1.0),
                ),
                false,
            );
            let name = self.fit(12.0, &themes::title(&th.name), cw - 24.0);
            self.text(x + 12.0, ry + 20.0, 12.0, &name, th.fg);
            if th.name == v.current {
                self.text(x + cw - 20.0, ry + 20.0, 12.0, "●", th.accent);
            }
            if self.hovered(h) {
                self.rect(r, Rgba::hex(t.text, aoskit::HOVER));
            }
            self.hits.push((r, h));
        }
        *y += v.themes.len().div_ceil(2) as f32 * 52.0;
    }

    fn session(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let (on, n) = v.session;
        self.switch(y, "Reopen apps at login", "", on, |b| {
            Hit::Do(Act::Session(b))
        });
        let line = match (on, n) {
            (false, _) => "Each login starts with an empty desktop.".into(),
            (true, 0) => "Apps open when you log out come back on their workspaces.".into(),
            (true, 1) => "1 app comes back on its workspace at the next login.".into(),
            (true, n) => format!("{n} apps come back on their workspaces at the next login."),
        };
        self.note(y, &line, t.dim);
        self.switch(y, "Live cards", "", v.cards, |b| Hit::Do(Act::Cards(b)));
        let line = if v.cards {
            "Players and agents show as cards. Super+Shift+N hides them."
        } else {
            "Hidden: they stay in the bar and Super+N. Permission requests still show."
        };
        self.note(y, line, t.dim);
    }

    fn backups(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let b = v.backup;
        let has = |l: &[String]| l.iter().any(|m| m == "backup");
        if v.welcome && !has(v.on) {
            self.note(
                y,
                "Encrypted daily backups to a drive, a server or the cloud.",
                t.dim,
            );
            if let Some(i) = v.catalog.iter().position(|m| m.name == "backup") {
                self.chip(self.x0, *y + 14.0, "Turn on", true, Hit::Do(Act::Module(i)));
                *y += 34.0;
            }
            return;
        }
        if !has(v.on) || !has(v.applied) {
            self.note(
                y,
                if v.welcome {
                    "On: it installs when you finish. Choose where backups go in Settings then."
                } else {
                    "Turn on the backup module in Modules, then install it."
                },
                t.dim,
            );
            return;
        }
        if !b.set {
            self.note(
                y,
                "Choose where backups go: a drive, a server or the cloud.",
                t.dim,
            );
            self.chip(
                self.x0,
                *y + 14.0,
                "Set up…",
                true,
                Hit::Do(Act::BackupSetup),
            );
            *y += 34.0;
            return;
        }
        let line = if b.state == "run" {
            "Backing up now…".into()
        } else {
            format!("Last backup: {}", backup::ago(b.last, v.now))
        };
        self.note(y, &line, t.text);
        if b.state == "fail" {
            self.note(y, &format!("The last try failed: {}", b.why), t.signal);
        }
        self.note(
            y,
            "Daily and encrypted: your files, keys and saved networks.",
            t.dim,
        );
        self.note(
            y,
            "Games, caches and downloads that come back are skipped.",
            t.dim,
        );
        let w = self.chip(
            self.x0,
            *y + 14.0,
            "Back up now",
            true,
            Hit::Do(Act::Backup),
        );
        self.chip(
            self.x0 + w + 4.0,
            *y + 14.0,
            "Change destination…",
            false,
            Hit::Do(Act::BackupSetup),
        );
        *y += 40.0;
        self.note(y, "After a reinstall: scripts/backup restore", t.dim);
    }

    fn power(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let pw = v.power;
        let has = |l: &[String]| l.iter().any(|m| m == "power");
        if !has(v.on) || !has(v.applied) {
            self.note(
                y,
                "Turn on the power module in Modules, then install it.",
                t.dim,
            );
            return;
        }
        self.chips(
            y,
            "Power profile",
            &power::NAMES.map(String::from),
            pw.profile,
            |i| Hit::Do(Act::Profile(i)),
        );
        let line = match pw.profile {
            0 => "Quieter and cooler: the fans and the CPU hold back.",
            1 => "Fast when you work, efficient when you don't.",
            _ => "Highest clocks and power limits, louder fans.",
        };
        self.note(y, line, t.dim);
        if pw.game {
            self.note(
                y,
                "A game is running: Performance until it exits.",
                t.accent,
            );
        } else if v.on.iter().any(|m| m == "gaming") {
            self.note(y, "Games always run at Performance.", t.dim);
        }
        *y += 10.0;
        self.chips(
            y,
            "Sleep when idle",
            &power::SLEEPS.map(String::from),
            pw.sleep,
            |i| Hit::Do(Act::Sleep(i)),
        );
        self.note(
            y,
            "Never while a video plays, a game runs or a window is fullscreen.",
            t.dim,
        );
        *y += 10.0;
        self.chip(
            self.x0,
            *y + 14.0,
            "Sleep now",
            false,
            Hit::Do(Act::Suspend),
        );
        *y += 34.0;
    }

    fn access(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let has = |l: &[String]| l.iter().any(|m| m == "a11y");
        if !has(v.on) || !has(v.applied) {
            self.note(
                y,
                "Turn on the a11y module in Modules, then install it.",
                t.dim,
            );
            return;
        }
        let a = v.a11y;
        self.chips(
            y,
            "Text size",
            &a11y::TEXTS.map(String::from),
            a11y::text(&a),
            |i| Hit::Do(Act::Text(i)),
        );
        self.note(
            y,
            "Super+= and Super+- step it. Tools grow as far as their window allows.",
            t.dim,
        );
        for o in a11y::OPTS {
            self.switch(y, o.name(), o.about(), o.on(&a), |b| {
                Hit::Do(Act::A11y(o, b))
            });
        }
        *y += 6.0;
        self.note(
            y,
            "Every panel: Tab moves, Enter presses, Left and Right move a slider.",
            t.dim,
        );
    }

    fn updates(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        let u = v.update;
        let has = |l: &[String]| l.iter().any(|m| m == "updates");
        if !has(v.on) || !has(v.applied) {
            self.note(
                y,
                "Turn on the updates module in Modules, then install it.",
                t.dim,
            );
            return;
        }
        let col = match u.state.as_str() {
            "fail" | "undone" => t.signal,
            _ => t.text,
        };
        self.note(y, &u.summary(v.now), col);
        let busy = matches!(u.state.as_str(), "check" | "run");
        let mut x = self.x0;
        if u.state == "reboot" {
            x += self.chip(x, *y + 14.0, "Restart now", true, Hit::Do(Act::Restart)) + 4.0;
        } else if u.state == "avail" {
            x += self.chip(
                x,
                *y + 14.0,
                "Update now",
                true,
                Hit::Do(Act::Update(false)),
            ) + 4.0;
        }
        if !busy {
            x += self.chip(
                x,
                *y + 14.0,
                "Check now",
                u.state != "avail" && u.state != "reboot",
                Hit::Do(Act::Check),
            ) + 4.0;
        }
        if u.undo && !busy {
            self.chip(
                x,
                *y + 14.0,
                "Roll back…",
                false,
                Hit::Do(Act::Update(true)),
            );
        }
        *y += 40.0;
        if u.state == "avail" {
            if !u.release.is_empty() {
                let how = if u.signed { "signed" } else { "not signed" };
                self.note(y, &format!("Agent OS {}, {how}", u.release), t.text);
                for c in u.os.iter().take(8) {
                    self.note(y, &format!("  {c}"), t.dim);
                }
                if u.os.len() > 8 {
                    self.note(y, &format!("  and {} more", u.os.len() - 8), t.dim);
                }
            }
            if !u.pkgs.is_empty() {
                self.note(y, "Packages", t.text);
                for [n, a, b] in u.pkgs.iter().take(12) {
                    self.note(y, &format!("  {n}  {a} → {b}"), t.dim);
                }
                if u.pkgs.len() > 12 {
                    self.note(y, &format!("  and {} more", u.pkgs.len() - 12), t.dim);
                }
            }
            *y += 8.0;
        }
        self.note(
            y,
            "A snapshot comes first. If the desktop doesn't start after an update,",
            t.dim,
        );
        self.note(
            y,
            "the third restart puts the earlier versions back by itself.",
            t.dim,
        );
    }

    /// The first-run setup's agent step: an agent module, or none.
    fn pick(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        for (k, (i, label)) in v.picks.iter().enumerate() {
            let on = v.picked == Some(k);
            let about = &v.catalog[*i].about;
            self.row(
                y,
                label,
                about,
                on,
                Hit::Do(Act::Pick(k)),
                if on { "" } else { "Use" },
                false,
                None,
            );
        }
        let none = v.picked.is_none();
        let act = if none { "" } else { "Use" };
        self.row(
            y,
            "None",
            "No AI agent for now",
            none,
            Hit::Do(Act::Pick(usize::MAX)),
            act,
            false,
            None,
        );
        *y += 12.0;
        self.note(y, "It installs when you finish. Super+A opens it.", t.dim);
        self.note(y, "Any other agent: ~/.config/agent-os/agents.txt", t.dim);
    }

    fn agent(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        if v.welcome {
            return self.pick(y);
        }
        if v.agents.is_empty() {
            self.note(y, "No AI agent is installed.", t.signal);
            self.note(
                y,
                "Turn one on in Modules (claude, codex, gemini), then install.",
                t.dim,
            );
            return;
        }
        for (i, (id, label, cmd)) in v.agents.iter().enumerate() {
            let on = id == v.agent;
            let h = Hit::Do(Act::Agent(i));
            self.row(
                y,
                label,
                cmd,
                on,
                h,
                if on { "" } else { "Use" },
                false,
                None,
            );
        }
        *y += 12.0;
        self.note(
            y,
            "Super+A, the bar, the palette and Super+Print open it.",
            t.dim,
        );
        self.note(
            y,
            "More agents: Modules, or your own in ~/.config/agent-os/agents.txt",
            t.dim,
        );
    }

    fn companion(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        self.label(y, "Pair a phone, tablet or laptop on this network");
        self.note(y, &companion::address(), t.text);
        self.note(
            y,
            "Open it there, then type the code this desktop shows.",
            t.dim,
        );
        *y += 12.0;
        self.label(y, "Paired devices");
        if v.devices.is_empty() {
            self.note(y, "None yet.", t.dim);
        }
        for d in v.devices {
            let when = format!("Paired {}", backup::ago(d.when, v.now));
            self.row(
                y,
                &d.name,
                &when,
                false,
                Hit::Do(Act::Forget(d.id())),
                "Forget",
                true,
                None,
            );
        }
    }

    fn modules(&mut self, y: &mut f32) {
        let (v, t) = (self.v, self.v.t);
        // What this machine was detected with: installed for it, nothing to pick.
        self.label(y, "This machine");
        for (_, about) in v.hw {
            self.note(y, about, t.text);
        }
        *y += 8.0;
        self.label(y, "Optional");
        for (i, m) in v.catalog.iter().enumerate() {
            // The setup asks for the agent a step earlier, and is itself running.
            if v.welcome && (m.name == "welcome" || v.picks.iter().any(|p| p.0 == i)) {
                continue;
            }
            let on = v.on.contains(&m.name);
            self.switch(y, &m.name, &m.about, on, |_| Hit::Do(Act::Module(i)));
        }
        *y += 12.0;
        if v.pending {
            self.note(y, "Changes take effect when the installer runs.", t.signal);
            self.chip(
                self.x0,
                *y + 14.0,
                "Install now",
                true,
                Hit::Do(Act::Install),
            );
            *y += 34.0;
        }
    }
}

impl P<'_, '_> {
    /// The setup's strip under step `i`: Skip on the left; Back and Next (on
    /// the last step, Finish) on the right.
    fn footer(&mut self, i: usize) {
        let (v, t) = (self.v, self.v.t);
        let y = v.h - FOOT;
        self.rect((RAIL, y, v.w - RAIL, FOOT), Rgba::hex(t.bg, 1.0));
        self.rect(
            (RAIL + PAD - 10.0, y, v.w - RAIL - 2.0 * PAD + 6.0, 1.0),
            Rgba::hex(t.dim, 0.3),
        );
        let cy = y + FOOT / 2.0;
        self.chip(
            self.x0 - 11.0,
            cy,
            "Skip setup",
            false,
            Hit::Do(Act::Finish(false)),
        );
        let (label, next) = match STEPS.get(i + 1) {
            Some(&s) => ("Next", Hit::Tab(s)),
            None => ("Finish", Hit::Do(Act::Finish(true))),
        };
        let w = caps_width(v.font, 10.0, label) + 24.0;
        let mut x = self.x1 - w;
        self.chip(x, cy, label, true, next);
        if i > 0 {
            x -= caps_width(v.font, 10.0, "Back") + 24.0 + 4.0;
            self.chip(x, cy, "Back", false, Hit::Tab(STEPS[i - 1]));
        }
    }
}

/// Paint the panel into `c` (physical pixels); returns the hit regions and
/// the height the open section needs, in layout units.
pub fn paint(c: &mut Canvas, v: &View) -> (Vec<(Rect, Hit)>, f32) {
    let t = v.t;
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    c.sheet(Rgba::hex(t.bg, 1.0), Rgba::hex(t.dim, 1.0), v.scale);
    // The kit's hairline grid under everything, aligned with the other surfaces.
    let (w, h) = (c.w as f32, c.h as f32);
    c.grid(
        (0.0, 0.0, w, h),
        24.0 * v.scale,
        v.scale.round().max(1.0),
        Rgba::hex(t.text, 0.025),
    );
    let mut p = P {
        c,
        v,
        hits: Vec::new(),
        x0: RAIL + PAD,
        x1: v.w - PAD - 4.0,
    };
    // The open section, scrolled.
    let top = PAD - v.scroll;
    let mut y = top;
    let step = STEPS.iter().position(|s| *s == v.sec).filter(|_| v.welcome);
    if let Some(i) = step {
        let k = v.scale;
        let c = Rgba::hex(t.dim, 1.0);
        let s = format!("Step {} of {}", i + 1, STEPS.len());
        p.c.caps(v.font, 10.0 * k, p.x0 * k, (y + 4.0) * k, &s, c);
        y += 16.0;
    }
    p.text(p.x0, y + 16.0, 19.0, v.sec.name(), t.text);
    y += 44.0;
    if !v.status.is_empty() {
        p.note(&mut y, v.status, t.signal);
    }
    match v.sec {
        Sec::Display => p.display(&mut y),
        Sec::Sound => p.sound(&mut y),
        Sec::Network => p.network(&mut y),
        Sec::Power => p.power(&mut y),
        Sec::Theme => p.theme(&mut y),
        Sec::Accessibility => p.access(&mut y),
        Sec::Session => p.session(&mut y),
        Sec::Backups => p.backups(&mut y),
        Sec::Updates => p.updates(&mut y),
        Sec::Companion => p.companion(&mut y),
        Sec::Agent => p.agent(&mut y),
        Sec::Modules => p.modules(&mut y),
    }
    let need = y - top + PAD + if v.welcome { FOOT } else { 0.0 };
    // The rail: section names (in the setup, its numbered steps); the open one
    // washed in the accent with a marker.
    let mut ry = PAD;
    if v.welcome {
        let k = v.scale;
        let c = Rgba::hex(t.accent, 1.0);
        p.c.caps(v.font, 11.0 * k, 22.0 * k, (ry + 10.0) * k, "Welcome", c);
        ry += 32.0;
    }
    // Hits run in reading order (the keyboard's): the section, the setup's
    // footer, then the rail.
    if let Some(i) = step {
        p.footer(i);
    }
    let rail: &[Sec] = if v.welcome { &STEPS } else { &SECS };
    for (i, &s) in rail.iter().enumerate() {
        let r = (8.0, ry, RAIL - 16.0, 36.0);
        let h = Hit::Tab(s);
        let open = s == v.sec;
        if open {
            p.slab(r, false, (t.accent, aoskit::SELECTED));
            p.rect((r.0, r.1, 2.0, r.3), Rgba::hex(t.accent, 1.0));
        } else if p.hovered(h) {
            p.slab(r, true, (t.text, aoskit::HOVER));
        }
        let mut x = 22.0;
        if v.welcome {
            // Steps already passed number in the accent.
            let n = format!("{}  ", i + 1);
            let c = if step.is_some_and(|k| i < k) {
                t.accent
            } else {
                t.dim
            };
            p.text(x, ry + 18.0, 13.0, &n, c);
            x += p.width(13.0, &n);
        }
        p.text(
            x,
            ry + 18.0,
            13.0,
            s.name(),
            if open { t.text } else { t.dim },
        );
        p.hits.push((r, h));
        ry += 40.0;
    }
    // A scroll hint: a thin bar at the right edge while there is more.
    if need > v.h {
        let (bh, by) = (v.h * v.h / need, v.scroll * v.h / need);
        p.rect((v.w - 4.0, by, 2.0, bh), Rgba::hex(t.text, 0.25));
    }
    (p.hits, need)
}
