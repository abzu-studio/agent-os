//! Layout, painting and hit testing, in logical pixels (times `scale` when
//! drawn). The panel's height follows its content: `paint` returns it.

use ab_glyph::FontVec;
use aosblue::bluez::{Bt, Dev};

use crate::draw::{Canvas, Rgba, text_width};
use crate::theme::Theme;

/// Transparent margin around the panel, for its shadow.
const MARGIN: f32 = 14.0;
const PAD: f32 = 18.0;
pub const W: f32 = 430.0;
const ROW: f32 = 46.0;
const NEAR: usize = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Connect,
    Disconnect,
    Pair,
    Trust,
    Forget,
}

impl Act {
    pub fn doing(self) -> &'static str {
        match self {
            Act::Connect => "Connecting…",
            Act::Disconnect => "Disconnecting…",
            Act::Pair => "Pairing…",
            Act::Trust => "Saving…",
            Act::Forget => "Removing…",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Close,
    Power,
    Scan,
    /// Index into `Bt::devs`.
    Dev(usize, Act),
    Answer(bool),
}

pub type Rect = (f32, f32, f32, f32);

pub fn hit(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter()
        .find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)
        .map(|h| h.1)
}

pub struct View<'a> {
    pub bt: &'a Bt,
    pub t: &'a Theme,
    pub font: &'a FontVec,
    pub scale: f32,
    /// Total height in logical pixels (from the last `paint`).
    pub h: f32,
    pub hover: Option<Hit>,
    /// Device path -> the action in flight on it.
    pub busy: &'a [(String, Act)],
    /// A pairing request waiting for an answer: device, code to compare.
    pub prompt: Option<(&'a str, Option<u32>)>,
    pub status: &'a str,
    /// The power switch's knob: position (0 off, 1 on) and press (0..1, may overshoot).
    pub knob: (f32, f32),
}

/// Paired devices (connected first), and named devices nearby (strongest first).
pub fn lists(bt: &Bt) -> (Vec<usize>, Vec<usize>) {
    let mut mine: Vec<usize> = (0..bt.devs.len()).filter(|&i| bt.devs[i].paired).collect();
    mine.sort_by_key(|&i| (!bt.devs[i].connected, bt.devs[i].label().to_lowercase()));
    let mut near: Vec<usize> = (0..bt.devs.len())
        .filter(|&i| !bt.devs[i].paired && !bt.devs[i].name.is_empty())
        .collect();
    near.sort_by_key(|&i| std::cmp::Reverse(bt.devs[i].rssi.unwrap_or(-128)));
    near.truncate(NEAR);
    (mine, near)
}

fn kind(d: &Dev) -> &'static str {
    match d.icon.as_str() {
        "phone" => "Phone",
        "audio-headset" | "audio-headphones" => "Headphones",
        "audio-card" => "Speaker",
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-gaming" => "Controller",
        "input-tablet" => "Tablet",
        "computer" => "Computer",
        _ => "Device",
    }
}

struct P<'a, 'b> {
    c: &'a mut Canvas<'b>,
    v: &'a View<'a>,
    hits: Vec<(Rect, Hit)>,
}

impl P<'_, '_> {
    fn rect(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let s = self.v.scale;
        self.c.rect(x * s, y * s, w * s, h * s, col);
    }
    fn ring(&mut self, (x, y, w, h): Rect, col: Rgba) {
        let s = self.v.scale;
        self.c.ring(x * s, y * s, w * s, h * s, s, col);
    }
    fn text(&mut self, x: f32, cy: f32, size: f32, s: &str, col: u32, a: f32) {
        let k = self.v.scale;
        self.c
            .text(self.v.font, size * k, x * k, cy * k, s, Rgba::hex(col, a));
    }
    fn width(&self, size: f32, s: &str) -> f32 {
        text_width(self.v.font, size, s)
    }
    /// Shorten `s` with an ellipsis to fit `max` pixels.
    fn fit(&self, size: f32, s: &str, max: f32) -> String {
        let mut out: String = s.into();
        while self.width(size, &out) > max && out.pop().is_some() {
            out = out.trim_end().to_owned();
            if self.width(size, &(out.clone() + "…")) <= max {
                return out + "…";
            }
        }
        out
    }
    /// The liquid-glass kit's Button surface, square: clear glass with a tint.
    fn glass(&mut self, r: Rect, hover: bool, tint: (u32, f32)) {
        let l = aosglass::button(r, hover as u8 as f32, 0.0, tint);
        let (w, h) = (self.c.w, self.c.h);
        aosglass::lens(self.c.buf, w, h, self.v.scale, &l, self.v.t.bg);
    }
    fn hovered(&self, h: Hit) -> bool {
        self.v.hover == Some(h)
    }
    /// A square text button ending at `right`; `on` fills it with `col`.
    /// Returns its left edge. `hit: None` draws it disabled.
    fn button(
        &mut self,
        right: f32,
        cy: f32,
        label: &str,
        on: bool,
        col: u32,
        hit: Option<Hit>,
    ) -> f32 {
        let t = self.v.t;
        let w = self.width(11.0, label) + 20.0;
        let r = (right - w, cy - 13.0, w, 26.0);
        let hover = hit.is_some_and(|h| self.hovered(h));
        // The liquid-glass kit's Button, square: clear glass, tinted when on.
        let tint = if on {
            (col, if hit.is_some() { 0.85 } else { 0.35 })
        } else {
            (t.text, if hover { 0.12 } else { 0.05 })
        };
        self.glass(r, hover, tint);
        let fg = match (on, hit.is_some()) {
            (true, _) => t.dark,
            (false, false) => t.dim,
            (false, true) if col == t.red => t.red,
            _ if hover => t.text,
            _ => t.fg,
        };
        self.text(r.0 + 10.0, cy, 11.0, label, fg, 1.0);
        if let Some(h) = hit {
            self.hits.push((r, h));
        }
        r.0
    }
    fn label(&mut self, y: &mut f32, s: &str) {
        let t = self.v.t;
        self.text(MARGIN + PAD, *y + 8.0, 10.0, s, t.dim, 0.85);
        *y += 22.0;
    }
    fn note(&mut self, y: &mut f32, s: &str, col: u32) {
        self.text(MARGIN + PAD, *y + 10.0, 12.0, s, col, 1.0);
        *y += 26.0;
    }

    fn device(&mut self, y: &mut f32, i: usize) {
        let (v, t) = (self.v, self.v.t);
        let d = &v.bt.devs[i];
        let busy = v.busy.iter().find(|b| b.0 == d.path).map(|b| b.1);
        let (x0, cy) = (MARGIN + PAD, *y + ROW / 2.0);
        let right = W - MARGIN - PAD;
        if v.hover
            .is_some_and(|h| matches!(h, Hit::Dev(j, _) if j == i))
        {
            self.rect(
                (MARGIN + 6.0, *y + 2.0, W - 2.0 * MARGIN - 12.0, ROW - 4.0),
                Rgba::hex(t.text, 0.03),
            );
        }
        // Buttons, right to left.
        let mut bx = right;
        let act = |a: Act| busy.is_none().then_some(Hit::Dev(i, a));
        if d.paired {
            bx = if d.connected {
                self.button(bx, cy, "Disconnect", false, t.accent, act(Act::Disconnect))
            } else {
                self.button(bx, cy, "Connect", true, t.accent, act(Act::Connect))
            } - 6.0;
            let trust = if d.trusted { "Trusted" } else { "Trust" };
            bx = self.button(bx, cy, trust, false, t.accent, act(Act::Trust)) - 6.0;
            bx = self.button(bx, cy, "Forget", false, t.red, act(Act::Forget)) - 6.0;
        } else {
            bx = self.button(bx, cy, "Pair", true, t.accent, act(Act::Pair)) - 6.0;
        }
        // State mark, name and the line under it.
        let mark = if d.connected { t.green } else { t.dim };
        self.rect(
            (x0, cy - 3.5, 7.0, 7.0),
            Rgba::hex(mark, if d.connected { 1.0 } else { 0.4 }),
        );
        let tx = x0 + 17.0;
        let name = self.fit(13.0, d.label(), bx - tx - 8.0);
        self.text(tx, cy - 8.0, 13.0, &name, t.text, 1.0);
        let mut sub = kind(d).to_owned();
        if let Some(b) = busy {
            sub = b.doing().into();
        } else if d.connected {
            sub += " · Connected";
            if let Some(p) = d.battery {
                sub += &format!(" · {p}%");
            }
        } else if !d.paired {
            sub += match d.rssi {
                Some(r) if r > -60 => " · Strong signal",
                Some(r) if r > -80 => " · Good signal",
                Some(_) => " · Weak signal",
                None => "",
            };
        }
        let sub = self.fit(11.0, &sub, bx - tx - 8.0);
        self.text(
            tx,
            cy + 9.0,
            11.0,
            &sub,
            if busy.is_some() { t.accent } else { t.dim },
            1.0,
        );
        *y += ROW;
    }
}

/// Paint the panel into `c` (physical pixels); returns the hit regions and
/// the height the content needs, in logical pixels.
pub fn paint(c: &mut Canvas, v: &View) -> (Vec<(Rect, Hit)>, f32) {
    let t = v.t;
    c.clear(Rgba(0.0, 0.0, 0.0, 0.0));
    let mut p = P {
        c,
        v,
        hits: Vec::new(),
    };
    let (pw, ph) = (W - 2.0 * MARGIN, v.h - 2.0 * MARGIN);
    let s = v.scale;
    p.c.glow(
        MARGIN * s,
        (MARGIN + 4.0) * s,
        pw * s,
        ph * s,
        MARGIN * s,
        Rgba::hex(0, 0.45),
    );
    // Glass over the compositor's blur (aoslive's look; the rim replaces the hairline).
    let sc = v.scale;
    let px = |q: f32| (q * sc).round() as usize;
    p.c.glass(
        px(MARGIN),
        px(MARGIN),
        px(pw),
        px(ph),
        Rgba::hex(t.bg, 0.7),
        10.0 * sc,
    );

    // Header: title, adapter name, power switch, close.
    let (x0, right) = (MARGIN + PAD, W - MARGIN - PAD);
    let mut y = MARGIN + PAD;
    let hy = y + 14.0;
    p.text(x0, hy, 20.0, "Bluetooth", t.text, 1.0);
    let a = v.bt.adapter.as_ref();
    if let Some(a) = a {
        let tw = p.width(20.0, "Bluetooth");
        let sub = if a.discoverable {
            format!("Visible as {}", a.name)
        } else {
            a.name.clone()
        };
        let col = if a.discoverable { t.accent } else { t.dim };
        p.text(x0 + tw + 12.0, hy + 1.0, 12.0, &sub, col, 1.0);
    }
    let close = (right - 28.0, hy - 14.0, 28.0, 28.0);
    let hov = p.hovered(Hit::Close);
    p.glass(close, hov, (t.text, if hov { 0.12 } else { 0.05 }));
    let (cx, cy, d) = (close.0 + 14.0, close.1 + 14.0, 4.5);
    for k in [-1.0, 1.0] {
        p.c.line(
            ((cx - d) * s, (cy - d * k) * s),
            ((cx + d) * s, (cy + d * k) * s),
            0.9 * s,
            Rgba::hex(t.text, 0.9),
        );
    }
    p.hits.push((close, Hit::Close));
    if a.is_some() {
        // Power: the liquid-glass kit's Switch, square. A track in design units of
        // 137 x 60 with a frosted 81 x 51 knob that swells 1.55x into a clear lens
        // while held or crossing (controls/Switch.tsx).
        let u = 22.0 / 60.0;
        let sw = (close.0 - 12.0 - 137.0 * u, hy - 11.0, 137.0 * u, 22.0);
        let hov = p.hovered(Hit::Power);
        let (pos, press) = v.knob;
        p.rect(sw, Rgba::hex(t.text, if hov { 0.16 } else { 0.1 }));
        p.rect(sw, Rgba::hex(t.accent, pos.clamp(0.0, 1.0)));
        let knob = (81.0, 51.0);
        let o = aosglass::Optics {
            refraction: 26.0,
            ..aosglass::SLIDER.scaled(knob.1 * 1.55 / 120.0)
        };
        let mut l = aosglass::pressed(press, knob, (knob.0 * 1.55, knob.1 * 1.55), 1.0, &o);
        l.x = sw.0 / u + 4.5 + knob.0 / 2.0 + pos * (137.0 - knob.0 - 9.0);
        l.y = sw.1 / u + 30.0;
        let dev = u * v.scale;
        let (cw, ch) = (p.c.w, p.c.h);
        aosglass::lens(p.c.buf, cw, ch, dev, &l, t.bg);
        p.hits.push((sw, Hit::Power));
    }
    y += 28.0 + 16.0;

    match a {
        None => {
            p.note(&mut y, "Bluetooth is not running.", t.text);
            p.note(&mut y, "sudo systemctl enable --now bluetooth", t.dim);
        }
        Some(a) if !a.powered => p.note(&mut y, "Bluetooth is off.", t.dim),
        Some(a) => {
            if let Some((name, code)) = v.prompt {
                let r = (x0, y, right - x0, 64.0);
                p.rect(r, Rgba::hex(t.accent, 0.12));
                p.ring(r, Rgba::hex(t.accent, 0.6));
                let ask = p.fit(13.0, &format!("Pair with {name}?"), 230.0);
                p.text(x0 + 12.0, y + 22.0, 13.0, &ask, t.text, 1.0);
                let line = match code {
                    Some(c) => format!("Check that it shows {c:06}"),
                    None => "It asked to pair with this PC".into(),
                };
                p.text(x0 + 12.0, y + 42.0, 11.0, &line, t.dim, 1.0);
                let bx = p.button(
                    right - 10.0,
                    y + 32.0,
                    "Pair",
                    true,
                    t.accent,
                    Some(Hit::Answer(true)),
                );
                p.button(
                    bx - 6.0,
                    y + 32.0,
                    "Reject",
                    false,
                    t.accent,
                    Some(Hit::Answer(false)),
                );
                y += 64.0 + 12.0;
            }
            if !v.status.is_empty() {
                let st = p.fit(12.0, v.status, right - x0);
                p.note(&mut y, &st, t.yellow);
            }
            let (mine, near) = lists(v.bt);
            p.label(&mut y, "MY DEVICES");
            if mine.is_empty() {
                p.note(&mut y, "No paired devices yet.", t.dim);
            }
            for i in mine {
                p.device(&mut y, i);
            }
            if a.discovering {
                y += 6.0;
                p.label(&mut y, "NEARBY");
                if near.is_empty() {
                    p.note(&mut y, "Searching…", t.dim);
                }
                for i in near {
                    p.device(&mut y, i);
                }
            }
            y += 10.0;
            let r = (x0, y, right - x0, 34.0);
            let on = a.discovering;
            let hov = p.hovered(Hit::Scan);
            p.glass(
                r,
                hov,
                if on {
                    (t.accent, if hov { 0.3 } else { 0.2 })
                } else {
                    (t.text, if hov { 0.12 } else { 0.05 })
                },
            );
            let label = if on {
                "Stop searching"
            } else {
                "Search for devices"
            };
            let w = p.width(12.0, label);
            p.text(
                r.0 + (r.2 - w) / 2.0,
                r.1 + 17.0,
                12.0,
                label,
                if on { t.accent } else { t.text },
                1.0,
            );
            p.hits.push((r, Hit::Scan));
            y += 34.0;
        }
    }
    (p.hits, y + PAD + MARGIN)
}
