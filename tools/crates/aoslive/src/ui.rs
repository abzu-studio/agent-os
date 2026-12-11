//! The cards: one per activity (a player, a notification, an agent session),
//! stacked, in the theme's colours. Controls appear on the card under the
//! pointer; a permission request shows its answers always. The notification
//! center is the same stack with a header and every notification.

use crate::agent::{Session, State};
use crate::art::Image;
use crate::draw::{Canvas, LiveTrace, Rgba, text_width};
use crate::media::{Player, Src};
use crate::notify::Note;
use crate::theme::Theme;
use ab_glyph::FontVec;
use std::time::Instant;

pub const W: f32 = 360.0;
pub const H: f32 = 84.0;
pub const GAP: f32 = 8.0;
/// The center's header row.
pub const HEAD: f32 = 44.0;
const PAD: f32 = 14.0;
const ART: f32 = 56.0;
const TX: f32 = PAD + ART + 14.0;
const BTN: f32 = 28.0;

pub type Rect = (f32, f32, f32, f32);

pub enum Card<'a> {
    Play(&'a Player),
    Note(&'a Note),
    Agent(&'a Session),
}

/// A control, by the index of its card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Prev(usize),
    Toggle(usize),
    Next(usize),
    Close(usize),
    /// A notification's action, by its place among the actions.
    Action(usize, usize),
    Allow(usize),
    Deny(usize),
    /// The center's "Clear all".
    Clear,
    /// A click on a card, not on a control.
    Open(usize),
}

pub struct View<'a> {
    pub cards: &'a [Card<'a>],
    /// The notification center is open; `notes` says whether it has any.
    pub center: bool,
    pub notes: bool,
    pub now: Instant,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    /// Pointer position, when it is over the cards.
    pub pointer: Option<(f32, f32)>,
    pub arts: &'a crate::art::Arts,
    /// Where working agents' traces are in their beat ([`aoskit::pulse`]).
    pub at: f32,
}

/// Where the cards start: below the center's header.
pub fn top(center: bool) -> f32 {
    if center { HEAD + GAP } else { 0.0 }
}

pub fn height(n: usize, center: bool) -> f32 {
    if center && n == 0 {
        return HEAD;
    }
    top(center) + n.max(1) as f32 * (H + GAP) - GAP
}

/// The card at height `y`.
pub fn card_at(y: f32, center: bool) -> Option<usize> {
    let y = y - top(center);
    (y >= 0.0 && y % (H + GAP) < H).then(|| (y / (H + GAP)) as usize)
}

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
        .map(|h| h.1)
}

/// `text` cut to `w` pixels with an ellipsis.
fn fit(font: &FontVec, size: f32, text: &str, w: f32) -> String {
    if text_width(font, size, text) <= w {
        return text.into();
    }
    let mut s: String = text.into();
    while !s.is_empty() && text_width(font, size, &format!("{s}…")) > w {
        s.pop();
    }
    format!("{}…", s.trim_end())
}

struct P<'c, 'b, 'v> {
    c: &'c mut Canvas<'b>,
    v: &'v View<'v>,
    hits: Vec<(Rect, Hit)>,
    /// The traces of agents at work, stepped between full redraws.
    live: Vec<LiveTrace>,
}

impl P<'_, '_, '_> {
    fn on(&self, r: Rect) -> bool {
        self.v
            .pointer
            .is_some_and(|q| q.0 >= r.0 && q.0 < r.0 + r.2 && q.1 >= r.1 && q.1 < r.1 + r.3)
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, k: Rgba) {
        let s = self.v.scale;
        self.c.rect(x * s, y * s, w * s, h * s, k);
    }
    fn text(&mut self, size: f32, x: f32, cy: f32, text: &str, k: u32, w: f32) {
        let (s, f) = (self.v.scale, self.v.font);
        let t = fit(f, size * s, text, w * s);
        self.c
            .text(f, size * s, x * s, cy * s, &t, Rgba::hex(k, 1.0));
    }
    /// The kit's flat button, ticked under the pointer, and a hit for it. `tint`
    /// fills it solid (the main answer).
    fn button(&mut self, r: Rect, h: Hit, tint: Option<u32>) -> bool {
        let (t, s) = (self.v.t, self.v.scale);
        let on = self.on(r);
        let fill = match tint {
            Some(k) => Rgba::hex(k, 1.0),
            None => Rgba::hex(t.fg, 0.07),
        };
        let tick = on.then(|| Rgba::hex(tint.map_or(t.accent, |_| t.text), 1.0));
        self.c.button(
            (r.0 * s, r.1 * s, r.2 * s, r.3 * s),
            fill,
            on as u8 as f32,
            tick,
        );
        self.hits.push((r, h));
        on
    }
    /// A labelled button in spaced capitals, right edge at `x1`. Returns its left edge.
    fn label(&mut self, x1: f32, y: f32, text: &str, h: Hit, tint: Option<u32>) -> f32 {
        let (s, t) = (self.v.scale, self.v.t);
        let w = aoskit::draw::caps_width(self.v.font, 11.0 * s, text) / s + 28.0;
        let on = self.button((x1 - w, y, w, BTN), h, tint);
        let k = match (tint, on) {
            (Some(_), _) => t.bg,
            (_, true) => t.text,
            _ => t.fg,
        };
        self.caps(11.0, x1 - w + 14.0, y + BTN / 2.0, text, k);
        x1 - w
    }
    /// A label in spaced capitals. Returns its width.
    fn caps(&mut self, size: f32, x: f32, cy: f32, text: &str, k: u32) -> f32 {
        let (s, f) = (self.v.scale, self.v.font);
        self.c
            .caps(f, size * s, x * s, cy * s, text, Rgba::hex(k, 1.0))
            / s
    }
    /// A status chip in capitals, right edge at `x1`: `k` text on a tint of itself,
    /// or the card colour on solid `k` when `solid`.
    fn chip(&mut self, x1: f32, cy: f32, text: &str, k: u32, solid: bool) {
        let (s, t) = (self.v.scale, self.v.t);
        let w = aoskit::draw::caps_width(self.v.font, 10.0 * s, text) / s + 12.0;
        let fill = Rgba::hex(k, if solid { 1.0 } else { 0.14 });
        self.c
            .solid((x1 - w) * s, (cy - 8.0) * s, w * s, 16.0 * s, fill);
        self.caps(10.0, x1 - w + 6.0, cy, text, if solid { t.bg } else { k });
    }
    /// The close cross, centred in `r`.
    fn cross(&mut self, r: Rect, h: Hit) {
        let s = self.v.scale;
        let on = self.button(r, h, None);
        let k = Rgba::hex(if on { self.v.t.text } else { self.v.t.fg }, 1.0);
        let (cx, cy, d) = ((r.0 + r.2 / 2.0) * s, (r.1 + r.3 / 2.0) * s, 4.5 * s);
        self.c.line((cx - d, cy - d), (cx + d, cy + d), 0.75 * s, k);
        self.c.line((cx - d, cy + d), (cx + d, cy - d), 0.75 * s, k);
    }
}

/// Paint the cards: their controls, and the traces that move while agents work.
pub fn paint(c: &mut Canvas, v: &View) -> (Vec<(Rect, Hit)>, Vec<LiveTrace>) {
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let mut p = P {
        c,
        v,
        hits: Vec::new(),
        live: Vec::new(),
    };
    let (t, s) = (v.t, v.scale);
    let px = |v: f32| (v * s).round() as usize;
    let tick = |p: &mut P, y: f32, h: f32, k: u32| {
        p.c.ticks(
            (0.0, y * s, W * s, h * s),
            (10.0 * s).round(),
            s.round().max(1.0),
            Rgba::hex(k, 1.0),
        );
    };
    if v.center {
        p.c.panel(0, 0, px(W), px(HEAD), Rgba::hex(t.bg, 1.0));
        tick(&mut p, 0.0, HEAD, t.dim);
        let title = if v.notes || !v.cards.is_empty() {
            "Telemetry"
        } else {
            "All quiet"
        };
        p.caps(11.0, PAD, HEAD / 2.0, title, t.dim);
        if v.notes {
            p.label(W - 8.0, (HEAD - BTN) / 2.0, "Clear", Hit::Clear, None);
        }
    }
    for (i, card) in v.cards.iter().enumerate() {
        let y0 = top(v.center) + i as f32 * (H + GAP);
        let hover = v.pointer.is_some_and(|q| q.1 >= y0 && q.1 < y0 + H);
        // Body: flat ink with corner ticks, lit in the card's signal colour (an agent
        // asking, a critical note) or the accent under the pointer.
        p.c.panel(0, px(y0), px(W), px(H), Rgba::hex(t.bg, 1.0));
        if hover {
            p.rect(0.0, y0, W, H, Rgba::hex(t.fg, aoskit::HOVER));
        }
        let k = match card {
            Card::Agent(a) if a.ask.is_some() || a.state == State::Waiting => t.yellow,
            Card::Note(n) if n.critical => t.red,
            _ if hover => t.accent,
            _ => t.dim,
        };
        tick(&mut p, y0, H, k);
        match card {
            Card::Play(pl) => player(&mut p, pl, i, y0, hover),
            Card::Note(n) => note(&mut p, n, i, y0, hover),
            Card::Agent(a) => agent(&mut p, a, i, y0, hover),
        }
    }
    (p.hits, p.live)
}

fn player(p: &mut P, pl: &Player, i: usize, y0: f32, hover: bool) {
    let (t, s, v) = (p.v.t, p.v.scale, p.v);
    let accent = Rgba::hex(if pl.playing { t.accent } else { t.dim }, 1.0);
    // Active fills rise from deep to bright accent; paused, they rest flat and dim.
    let ab = (
        Rgba::hex(if pl.playing { t.deep } else { t.dim }, 1.0),
        accent,
    );
    // The tile: the cover, or equalizer bars for an app, the Bluetooth rune for a phone.
    let (cx, cy) = (PAD + ART / 2.0, y0 + PAD + ART / 2.0);
    match (v.arts.get(&pl.art), pl.src) {
        (Some(a), _) => {
            p.c.image(PAD * s, (y0 + PAD) * s, ART * s, a);
            if !pl.playing {
                p.rect(PAD, y0 + PAD, ART, ART, Rgba::hex(t.dark, 0.45));
            }
        }
        (None, Src::Mpris) => {
            p.rect(PAD, y0 + PAD, ART, ART, Rgba::hex(t.fg, 0.06));
            let off = Rgba::hex(t.fg, 0.08);
            for (k, hgt) in [0.45f32, 1.0, 0.7, 0.85].iter().enumerate() {
                let x = cx - 13.0 + k as f32 * 7.0;
                let r = (x * s, (cy - 12.0) * s, 5.0 * s, 24.0 * s);
                p.c.meter(r, *hgt, ab, off, true, 2.0 * s, 1.0 * s);
            }
        }
        (None, Src::Bt) => {
            p.rect(PAD, y0 + PAD, ART, ART, Rgba::hex(t.fg, 0.06));
            let pts = [
                (cx - 7.0, cy - 6.0),
                (cx + 6.0, cy + 6.0),
                (cx, cy + 12.0),
                (cx, cy - 12.0),
                (cx + 6.0, cy - 6.0),
                (cx - 7.0, cy + 6.0),
            ];
            for w in pts.windows(2) {
                p.c.line(
                    (w[0].0 * s, w[0].1 * s),
                    (w[1].0 * s, w[1].1 * s),
                    1.0 * s,
                    accent,
                );
            }
        }
    }

    // Controls on hover; they take the right side of the text column.
    let right = if hover {
        let bx = W - PAD - 3.0 * BTN;
        for (k, h) in [Hit::Prev(i), Hit::Toggle(i), Hit::Next(i)]
            .into_iter()
            .enumerate()
        {
            let r = (bx + k as f32 * BTN, y0 + 22.0, BTN, BTN);
            let on = p.button(r, h, None);
            let k = Rgba::hex(if on { t.text } else { t.fg }, 1.0);
            icon(
                p.c,
                h,
                pl.playing,
                (r.0 + BTN / 2.0) * s,
                (r.1 + BTN / 2.0) * s,
                s,
                k,
            );
        }
        bx - 8.0
    } else {
        W - PAD
    };
    // Content only: the title, then who and where. Progress says the time.
    let title = if pl.title.is_empty() {
        "Playing"
    } else {
        &pl.title
    };
    p.text(15.0, TX, y0 + 33.0, title, t.text, right - TX);
    let sub = match (pl.artist.is_empty(), pl.source.is_empty()) {
        (true, _) => pl.source.clone(),
        (_, true) => pl.artist.clone(),
        _ => format!("{}  ·  {}", pl.artist, pl.source),
    };
    // fg, not dim: the dim colour drowns on ink over a light window.
    p.text(12.0, TX, y0 + 52.0, &sub, t.fg, right - TX);
    // Progress along the bottom of the text column.
    if pl.len > 0 {
        let w = W - PAD - TX;
        let done = (pl.position(v.now) as f32 / pl.len as f32).clamp(0.0, 1.0);
        let r = (TX * s, (y0 + 63.0) * s, w * s, 5.0 * s);
        p.c.meter(r, done, ab, Rgba::hex(t.fg, 0.10), false, 3.0 * s, 2.0 * s);
    }
}

fn note(p: &mut P, n: &Note, i: usize, y0: f32, hover: bool) {
    let (t, s) = (p.v.t, p.v.scale);
    // The tile: the sender's picture or icon, else its initial on the accent.
    match n.image.as_ref().or_else(|| p.v.arts.get(&n.icon)) {
        Some(a) => p.c.image(PAD * s, (y0 + PAD) * s, ART * s, a),
        None => {
            p.rect(PAD, y0 + PAD, ART, ART, Rgba::hex(t.accent, 1.0));
            let name = if n.app.is_empty() { &n.summary } else { &n.app };
            let l: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            let w = text_width(p.v.font, 22.0 * s, &l) / s;
            p.text(
                22.0,
                PAD + (ART - w) / 2.0,
                y0 + PAD + ART / 2.0,
                &l,
                t.bg,
                ART,
            );
        }
    }
    let mut right = W - PAD;
    if hover {
        p.cross((W - 8.0 - BTN, y0 + 8.0, BTN, BTN), Hit::Close(i));
        right = W - 8.0 - BTN - 4.0;
    }
    let (title, sub) = match (n.summary.is_empty(), n.body.is_empty()) {
        (true, _) => (n.app.as_str(), n.body.as_str()),
        (_, true) => (n.summary.as_str(), n.app.as_str()),
        _ => (n.summary.as_str(), n.body.as_str()),
    };
    p.text(15.0, TX, y0 + 30.0, title, t.text, right - TX);
    // On hover, the sender's actions take the second line.
    let acts: Vec<_> = n
        .actions
        .iter()
        .enumerate()
        .filter(|a| a.1.0 != "default" && !a.1.1.is_empty())
        .take(3)
        .collect();
    if hover && !acts.is_empty() {
        let mut x1 = W - 8.0;
        for (k, a) in acts.iter().rev() {
            x1 = p.label(x1, y0 + H - 8.0 - BTN, &a.1, Hit::Action(i, *k), None) - 4.0;
        }
    } else {
        p.text(12.0, TX, y0 + 52.0, sub, t.fg, W - PAD - TX);
    }
}

fn agent(p: &mut P, a: &Session, i: usize, y0: f32, _hover: bool) {
    let (t, s) = (p.v.t, p.v.scale);
    let (k, kind, chip) = match (a.state, &a.ask) {
        (_, Some(_)) | (State::Waiting, _) => (t.yellow, aoskit::Trace::Wait, "Hold"),
        (State::Working, _) => (t.accent, aoskit::Trace::Run, "Run"),
        _ => (t.green, aoskit::Trace::Flat, "Done"),
    };
    // The tile: the session's channel, its scope trace on a dark screen.
    p.rect(PAD, y0 + PAD, ART, ART, Rgba::hex(t.fg, 0.06));
    let r = (
        (PAD + 6.0) * s,
        (y0 + PAD + 14.0) * s,
        (ART - 12.0) * s,
        28.0 * s,
    );
    // It beats while the agent works, and rests still otherwise.
    let col = Rgba::hex(k, 1.0);
    if kind == aoskit::Trace::Run {
        let l = p.c.live_trace(r, kind, 0.3, 1.3 * s, col, p.v.at);
        p.live.push(l);
    } else {
        p.c.trace(r, kind, 0.3, 1.3 * s, col);
    }
    let project = if a.project.is_empty() {
        a.label()
    } else {
        &a.project
    };
    // The status chip, solid while it waits on you.
    p.chip(W - PAD, y0 + 24.0, chip, k, kind == aoskit::Trace::Wait);
    let cw = aoskit::draw::caps_width(p.v.font, 10.0 * s, chip) / s + 20.0;
    let Some(ask) = &a.ask else {
        let state = match a.state {
            State::Working => "Working",
            State::Waiting => "Waiting for you",
            _ => "Done",
        };
        p.text(15.0, TX, y0 + 24.0, project, t.text, W - PAD - TX - cw);
        let sub = if a.what.is_empty() {
            format!("{}  ·  {state}", a.label())
        } else {
            format!("{}  ·  {state}  ·  {}", a.label(), a.what)
        };
        p.text(12.0, TX, y0 + 44.0, &sub, t.fg, W - PAD - TX);
        // The live edge: a long trace along the text column while it works.
        if a.state == State::Working {
            let r = (TX * s, (y0 + 58.0) * s, (W - PAD - TX) * s, 14.0 * s);
            let l = p.c.live_trace(r, kind, 0.0, 1.1 * s, col, p.v.at);
            p.live.push(l);
        }
        return;
    };
    // A permission request: what it wants, and the answers, always shown.
    p.text(15.0, TX, y0 + 24.0, project, t.text, W - PAD - TX - cw);
    p.text(
        12.0,
        TX,
        y0 + 42.0,
        &format!("{}  ·  {}", ask.tool, ask.detail),
        t.fg,
        W - PAD - TX,
    );
    let x = p.label(
        W - 8.0,
        y0 + H - 8.0 - BTN,
        "Allow",
        Hit::Allow(i),
        Some(t.accent),
    );
    p.label(x - 4.0, y0 + H - 8.0 - BTN, "Deny", Hit::Deny(i), None);
}

fn icon(c: &mut Canvas, h: Hit, playing: bool, x: f32, y: f32, s: f32, k: Rgba) {
    let tri = |c: &mut Canvas, x: f32, dir: f32| {
        c.poly(
            &[
                (x - 4.5 * s * dir, y - 5.5 * s),
                (x + 4.5 * s * dir, y),
                (x - 4.5 * s * dir, y + 5.5 * s),
            ],
            k,
        )
    };
    match h {
        Hit::Prev(_) => {
            c.rect(x - 6.0 * s, y - 5.5 * s, 2.0 * s, 11.0 * s, k);
            tri(c, x + 1.0 * s, -1.0);
        }
        Hit::Next(_) => {
            tri(c, x - 1.0 * s, 1.0);
            c.rect(x + 4.0 * s, y - 5.5 * s, 2.0 * s, 11.0 * s, k);
        }
        Hit::Toggle(_) if playing => {
            c.rect(x - 4.5 * s, y - 6.0 * s, 3.0 * s, 12.0 * s, k);
            c.rect(x + 1.5 * s, y - 6.0 * s, 3.0 * s, 12.0 * s, k);
        }
        Hit::Toggle(_) => tri(c, x + 1.0 * s, 1.0),
        _ => {}
    }
}
