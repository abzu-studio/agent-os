//! Layout and painting. Pure: takes state, paints a buffer, returns the
//! clickable regions. Nothing here talks to Wayland or Hyprland.

use crate::draw::{Canvas, Rgba, text_width};
use ab_glyph::FontVec;

/// Colours from the active Agent OS theme,
/// `~/.config/agent-os/theme/colors.toml` (Omarchy's format).
#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub bg: u32,
    pub fg: u32,
    pub dim: u32,
    pub accent: u32,
    /// The theme's `signal` (else `yellow`): your agent's spark, an agent waiting
    /// for an answer, trouble.
    pub signal: u32,
    /// The theme's red: recording, live.
    pub red: u32,
    /// `mode = "light"`: the day theme is on.
    pub light: bool,
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Theme {
            bg: 0x0e0e10,
            fg: 0xe8e6e3,
            dim: 0x8a8784,
            accent: 0x8a93ff,
            signal: 0xffcc66,
            red: 0xf7768e,
            light: false,
        };
        let home = std::env::var_os("HOME").unwrap_or_default();
        let file = std::path::Path::new(&home).join(".config/agent-os/theme/colors.toml");
        let mut signal = None;
        for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.trim() == "mode" {
                t.light = v.trim().trim_matches('"') == "light";
            }
            let Ok(v) = u32::from_str_radix(v.trim().trim_matches('"').trim_start_matches('#'), 16)
            else {
                continue;
            };
            match k.trim() {
                "dark_background" => t.bg = v,
                "bright_foreground" => t.fg = v,
                "dark_foreground" => t.dim = v,
                "accent" => t.accent = v,
                "yellow" => t.signal = v,
                "signal" => signal = Some(v),
                "red" => t.red = v,
                _ => {}
            }
        }
        t.signal = signal.unwrap_or(t.signal);
        t
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Your AI agent (aosagent).
    Agent,
    Bluetooth,
    DayNight,
    /// The power profile's gauge: the next profile.
    Power,
    Fullscreen,
    /// The notification center (aoslive), from the bell or the session count.
    Center,
    /// Settings, Updates: an update ready, a restart due, or one that failed.
    Update,
    /// Cast is recording or live: stop it.
    Cast,
    Workspace(i32),
}

/// What the update arrow says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Upd {
    /// Updates are ready to install.
    Ready,
    /// Updated: restart to finish.
    Restart,
    /// The last update failed or was rolled back.
    Trouble,
}

impl Upd {
    /// From the first word of ~/.config/agent-os/update.state.
    pub fn from_state(s: &str) -> Option<Self> {
        match s.split(' ').next()? {
            "avail" => Some(Upd::Ready),
            "reboot" => Some(Upd::Restart),
            "fail" | "undone" => Some(Upd::Trouble),
            _ => None,
        }
    }
}

/// Clickable rectangle in logical pixels.
#[derive(Clone, Copy)]
pub struct Hit {
    pub x0: f32,
    pub x1: f32,
    pub action: Action,
}

pub fn hit_at(hits: &[Hit], x: f64) -> Option<Action> {
    let x = x as f32;
    hits.iter()
        .find(|h| x >= h.x0 && x < h.x1)
        .map(|h| h.action)
}

pub struct View<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub workspaces: &'a [i32],
    pub active: i32,
    pub fullscreen: bool,
    pub clock: Option<&'a str>,
    /// The companion app (aospad) has a client connected.
    pub companion: bool,
    /// You have an agent (aosagent's registry): its spark is lit.
    pub agent: bool,
    /// aoslive: (unread notifications, agent sessions working, requests waiting).
    pub live: (usize, usize, usize),
    /// Module power: 0 saver, 1 balanced, 2 performance; None when it is off.
    pub power: Option<u8>,
    /// BlueZ: None without an adapter, else (powered, devices connected).
    pub bluetooth: Option<(bool, usize)>,
    /// The system battery (laptops).
    pub battery: Option<aosset::battery::Battery>,
    /// scripts/update: something to see (`Upd`), or None.
    pub update: Option<Upd>,
    /// Module cast: 0 idle, 1 recording, 2 live, 3 both.
    pub cast: u8,
    /// What the pointer is over, and how far its tint has faded in (0..1).
    pub hover: Option<(Action, f32)>,
    /// The accent marker under the active workspace: x and width, logical
    /// pixels. It glides between workspaces on a spring (main.rs).
    pub marker: (f32, f32),
    pub font: Option<&'a FontVec>,
    pub font_size: f32,
    pub theme: Theme,
    /// Where a working agent's trace is in its beat ([`aoskit::pulse`]).
    pub at: f32,
}

/// Paint the bar into `c` (physical pixels) and return the hit regions, and the
/// agents' trace while one works: it moves between full redraws.
pub fn paint(c: &mut Canvas, v: &View) -> (Vec<Hit>, Option<aoskit::draw::LiveTrace>) {
    let s = v.scale as f32;
    let w = v.width as f32;
    let h = v.height as f32;
    let cy = h / 2.0 * s;
    let mut hits = Vec::with_capacity(v.workspaces.len() + 2);
    let mut live = None;
    let t = v.theme;
    let fg = Rgba::hex(t.fg, 1.0);

    // A flat ink strip: nothing behind it is blurred or read back.
    let (bw, bh) = (c.w, c.h);
    c.panel(0, 0, bw, bh, Rgba::hex(t.bg, 1.0));
    let tint = |a: f32| Rgba::hex(t.fg, a);
    let hover_on = |act: Action| match v.hover {
        Some((h, a)) if h == act => Some(tint(aoskit::HOVER * a)),
        _ => None,
    };
    let chip = |c: &mut Canvas, x: f32, w: f32, fill: Rgba| {
        c.rect(x * s, 5.0 * s, w * s, (h - 10.0) * s, fill)
    };

    // Left: workspace numbers; the active one sits on a solid accent marker that
    // slides between them.
    if let Some(font) = v.font {
        let (mx, mw) = v.marker;
        if mw > 0.0 {
            chip(c, mx, mw, Rgba::hex(t.accent, 1.0));
        }
        for (ws, x, pw) in slots(font, v.font_size, s, h, v.workspaces) {
            let action = Action::Workspace(ws);
            if ws != v.active
                && let Some(f) = hover_on(action)
            {
                chip(c, x, pw, f);
            }
            let color = if ws == v.active {
                Rgba::hex(t.bg, 1.0)
            } else {
                Rgba::hex(t.dim, 1.0)
            };
            if ws < 0 {
                modules_icon(c, (x + pw / 2.0) * s, cy, v.font_size * 0.27 * s, color);
            } else {
                let label = ws.to_string();
                let tw = text_width(font, v.font_size * s, &label) / s;
                c.text(
                    font,
                    v.font_size * s,
                    (x + (pw - tw) / 2.0) * s,
                    cy,
                    &label,
                    color,
                );
            }
            hits.push(Hit {
                x0: x,
                x1: x + pw,
                action,
            });
        }
    }

    // Centre: your agent's spark, in the theme's signal colour (dim with none), and beside it the companion app, a small
    // lit tablet, only while one is connected.
    let (r, tw, th) = (8.0, 12.0, 16.0);
    let sx = w / 2.0;
    if let Some(f) = hover_on(Action::Agent) {
        chip(c, sx - h / 2.0 + 5.0, h - 10.0, f);
    }
    spark(
        c,
        sx * s,
        cy,
        r * s,
        Rgba::hex(if v.agent { t.signal } else { t.dim }, 1.0),
    );
    hits.push(Hit {
        x0: sx - h / 2.0 + 3.0,
        x1: sx + h / 2.0 - 3.0,
        action: Action::Agent,
    });
    // Left of it, the agent sessions at work: a scope trace (heartbeat while they work, a
    // square wave in the signal colour while one waits for an answer) and how many. Only the
    // heartbeat moves, its own pixels alone (main.rs). A click opens their cards;
    // a right click shows or hides them.
    let (_, working, asking) = v.live;
    if let (Some(font), n @ 1..) = (v.font, working + asking) {
        let label = n.to_string();
        let tw = text_width(font, v.font_size * s, &label) / s;
        let sw = 56.0;
        let lw = sw + 8.0 + tw + 16.0;
        let x = sx - h / 2.0 + 3.0 - lw;
        if let Some(f) = hover_on(Action::Center) {
            chip(c, x, lw, f);
        }
        let (k, kind) = if asking > 0 {
            (t.signal, aoskit::Trace::Wait)
        } else {
            (t.accent, aoskit::Trace::Run)
        };
        let col = Rgba::hex(k, 1.0);
        let r = ((x + 8.0) * s, cy - 7.0 * s, sw * s, 14.0 * s);
        if kind == aoskit::Trace::Run {
            live = Some(c.live_trace(r, kind, 0.0, 1.2 * s, col, v.at));
        } else {
            c.trace(r, kind, 0.0, 1.2 * s, col);
        }
        c.text(
            font,
            v.font_size * s,
            (x + 8.0 + sw + 8.0) * s,
            cy,
            &label,
            col,
        );
        hits.push(Hit {
            x0: x,
            x1: x + lw,
            action: Action::Center,
        });
    }
    if v.companion {
        let (tx, ty) = ((sx + r + 12.0) * s, cy - th / 2.0 * s);
        c.rect(tx, ty, tw * s, th * s, Rgba::hex(t.fg, 0.85));
        c.rect(
            tx + s,
            ty + s,
            (tw - 2.0) * s,
            (th - 2.0) * s - 2.0 * s,
            Rgba::hex(t.accent, 1.0),
        );
    }

    // Right: clock, and the fullscreen toggle to its left.
    let mut right = w - 12.0;
    if let (Some(font), Some(clock)) = (v.font, v.clock) {
        let tw = text_width(font, v.font_size * s, clock) / s;
        right -= tw;
        c.text(font, v.font_size * s, right * s, cy, clock, fg);
        right -= 10.0;
    }
    // Left of it, on a laptop: the charge, in the accent while charging, in
    // the signal colour when low on battery.
    if let (Some(font), Some(bat)) = (v.font, v.battery) {
        let col = Rgba::hex(
            match bat {
                _ if bat.charging => t.accent,
                _ if !bat.plugged && bat.pct <= 15 => t.signal,
                _ => t.fg,
            },
            1.0,
        );
        let (iw, ih) = (17.0, 9.0);
        right -= iw + 2.0;
        battery_icon(c, right * s, cy, iw * s, ih * s, s, bat.pct, col);
        let label = format!("{}%", bat.pct);
        let tw = text_width(font, v.font_size * 0.85 * s, &label) / s;
        right -= tw + 5.0;
        c.text(font, v.font_size * 0.85 * s, right * s, cy, &label, col);
        right -= 10.0;
    }
    // Left of it, while Cast (module cast) records or streams: a red square
    // and REC / LIVE; a click stops both.
    if let (Some(font), Some(label)) = (
        v.font,
        ["REC", "LIVE", "REC LIVE"].get(v.cast.wrapping_sub(1) as usize),
    ) {
        let size = v.font_size * 0.85;
        let tw = text_width(font, size * s, label) / s;
        let x0 = right - tw - 18.0;
        if let Some(f) = hover_on(Action::Cast) {
            chip(c, x0 - 4.0, right - x0 + 6.0, f);
        }
        let red = Rgba::hex(t.red, 1.0);
        c.rect(x0 * s, cy - 3.5 * s, 7.0 * s, 7.0 * s, red);
        c.text(font, size * s, (right - tw) * s, cy, label, red);
        hits.push(Hit {
            x0: x0 - 4.0,
            x1: right + 2.0,
            action: Action::Cast,
        });
        right = x0 - 10.0;
    }
    let b = h - 8.0;
    let mut bx = right - b;
    if let Some(f) = hover_on(Action::Fullscreen) {
        chip(c, bx, b, f);
    }
    let icon = if v.fullscreen {
        Rgba::hex(t.accent, 1.0)
    } else {
        fg
    };
    fullscreen_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, v.fullscreen, icon);
    hits.push(Hit {
        x0: bx,
        x1: bx + b,
        action: Action::Fullscreen,
    });

    // Left of it: the Bluetooth rune, lit while a device is connected,
    // dim while the radio is off. Opens the Bluetooth panel (aosblue).
    if let Some((on, connected)) = v.bluetooth {
        bx -= 4.0 + b;
        if let Some(f) = hover_on(Action::Bluetooth) {
            chip(c, bx, b, f);
        }
        let col = match (on, connected) {
            (true, 0) => fg,
            (true, _) => Rgba::hex(t.accent, 1.0),
            _ => Rgba::hex(t.dim, 0.45),
        };
        bluetooth_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, col);
        hits.push(Hit {
            x0: bx,
            x1: bx + b,
            action: Action::Bluetooth,
        });
    }

    // Then the update arrow, only while there is something to see: an
    // update ready (accent dot), a restart due (accent), trouble (signal).
    if let Some(u) = v.update {
        bx -= 4.0 + b;
        if let Some(f) = hover_on(Action::Update) {
            chip(c, bx, b, f);
        }
        let col = match u {
            Upd::Ready => fg,
            Upd::Restart => Rgba::hex(t.accent, 1.0),
            Upd::Trouble => Rgba::hex(t.signal, 1.0),
        };
        update_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, col);
        if u == Upd::Ready {
            let d = 2.5 * s;
            c.rect(
                (bx + b / 2.0) * s + 3.5 * s,
                cy - 7.0 * s,
                d,
                d,
                Rgba::hex(t.accent, 1.0),
            );
        }
        hits.push(Hit {
            x0: bx,
            x1: bx + b,
            action: Action::Update,
        });
    }

    // Then the power profile's gauge (module power): the needle low, level or
    // high, accent at performance; a click moves to the next profile.
    if let Some(p) = v.power {
        bx -= 4.0 + b;
        if let Some(f) = hover_on(Action::Power) {
            chip(c, bx, b, f);
        }
        let col = match p {
            0 => Rgba::hex(t.dim, 1.0),
            1 => fg,
            _ => Rgba::hex(t.accent, 1.0),
        };
        gauge_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, p, col);
        hits.push(Hit {
            x0: bx,
            x1: bx + b,
            action: Action::Power,
        });
    }

    // Then light/dark: the sun by day, the moon by night; a click flips it
    // until the next scheduled switch (scripts/daynight toggle).
    bx -= 4.0 + b;
    if let Some(f) = hover_on(Action::DayNight) {
        chip(c, bx, b, f);
    }
    mode_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, t.light, fg);
    hits.push(Hit {
        x0: bx,
        x1: bx + b,
        action: Action::DayNight,
    });

    // Then the notification center's bell, with an accent dot while
    // something arrived since it was last opened.
    bx -= 4.0 + b;
    if let Some(f) = hover_on(Action::Center) {
        chip(c, bx, b, f);
    }
    bell_icon(c, (bx + b / 2.0) * s, cy, 6.5 * s, s, fg);
    if v.live.0 > 0 {
        let d = 2.5 * s;
        c.rect(
            (bx + b / 2.0) * s + 3.5 * s,
            cy - 7.0 * s,
            d,
            d,
            Rgba::hex(t.accent, 1.0),
        );
    }
    hits.push(Hit {
        x0: bx,
        x1: bx + b,
        action: Action::Center,
    });

    (hits, live)
}

/// A gauge: the upper half of a ring and a needle from its hub, pointing left
/// (level 0), up (1) or right (2), a little above level at the sides; `r` in radius.
fn gauge_icon(c: &mut Canvas, cx: f32, cy: f32, r: f32, level: u8, col: Rgba) {
    let (hy, w) = (cy + r * 0.35, r * 0.16);
    let bb = (cx - r - 1.0, hy - r - 1.0, cx + r + 1.0, hy + w + 1.0);
    c.shape(bb, col, |x, y| {
        let ring = ((x - cx).hypot(y - hy) - r * 0.95).abs() - w;
        ring.max(y - hy)
    });
    let a = std::f32::consts::PI * (1.1 + 0.4 * f32::from(level.min(2)));
    let (dy, dx) = a.sin_cos();
    c.line((cx, hy), (cx + dx * r * 0.62, hy + dy * r * 0.62), w, col);
}

/// A sun (disc and eight rays) or a crescent moon, `r` in radius.
fn mode_icon(c: &mut Canvas, cx: f32, cy: f32, r: f32, light: bool, col: Rgba) {
    let disc = move |x: f32, y: f32, ox: f32, oy: f32, rr: f32| (x - ox).hypot(y - oy) - rr;
    let bb = (cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0);
    if light {
        c.shape(bb, col, |x, y| disc(x, y, cx, cy, r * 0.42));
        for i in 0..8 {
            let (dy, dx) = (std::f32::consts::FRAC_PI_4 * i as f32).sin_cos();
            c.line(
                (cx + dx * r * 0.66, cy + dy * r * 0.66),
                (cx + dx * r, cy + dy * r),
                r * 0.08,
                col,
            );
        }
    } else {
        // A disc with an offset disc bitten out of its upper right.
        let (ox, oy) = (cx + r * 0.45, cy - r * 0.35);
        c.shape(bb, col, |x, y| {
            disc(x, y, cx, cy, r * 0.85).max(-disc(x, y, ox, oy, r * 0.7))
        });
    }
}

/// A square battery `w` by `h` from `x`, filled to `pct`, with its terminal
/// on the right.
#[allow(clippy::too_many_arguments)]
fn battery_icon(c: &mut Canvas, x: f32, cy: f32, w: f32, h: f32, s: f32, pct: u8, col: Rgba) {
    let (t, y) = (s, cy - h / 2.0);
    let body = w - 2.0 * s;
    c.rect(x, y, body, t, col);
    c.rect(x, y + h - t, body, t, col);
    c.rect(x, y, t, h, col);
    c.rect(x + body - t, y, t, h, col);
    c.rect(x + body, cy - h / 4.0, 2.0 * s, h / 2.0, col);
    let fill = (body - 4.0 * t) * pct as f32 / 100.0;
    c.rect(x + 2.0 * t, y + 2.0 * t, fill, h - 4.0 * t, col);
}

/// A bell, `half` tall either side of `cy`: a dome on flared sides, a lip,
/// and the clapper.
fn bell_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, col: Rgba) {
    let t = 0.75 * s;
    let (r, top) = (half * 0.55, cy - half * 0.35);
    let mut pts: Vec<(f32, f32)> = (0..=8)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 8.0);
            (cx + a.cos() * r, top + a.sin() * r)
        })
        .collect();
    pts.insert(0, (cx - half * 0.75, cy + half * 0.55));
    pts.push((cx + half * 0.75, cy + half * 0.55));
    pts.push(pts[0]);
    for p in pts.windows(2) {
        c.line(p[0], p[1], t, col);
    }
    c.line(
        (cx - half * 0.2, cy + half * 0.85),
        (cx + half * 0.2, cy + half * 0.85),
        t,
        col,
    );
}

/// The workspace buttons: (number, x, width) in logical pixels.
pub fn slots(font: &FontVec, size: f32, s: f32, h: f32, ws: &[i32]) -> Vec<(i32, f32, f32)> {
    let mut x = 6.0;
    ws.iter()
        .map(|&n| {
            let label = if n < 0 { "0".into() } else { n.to_string() };
            let w = (h - 6.0).max(text_width(font, size * s, &label) / s + 16.0);
            x += w;
            (n, x - w, w)
        })
        .collect()
}

/// The modules workspace: four square tiles, `q` wide each.
fn modules_icon(c: &mut Canvas, cx: f32, cy: f32, q: f32, col: Rgba) {
    let g = q * 0.4;
    for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        c.rect(
            cx - q - g / 2.0 + i * (q + g),
            cy - q - g / 2.0 + j * (q + g),
            q,
            q,
            col,
        );
    }
}

/// The agent mark: a twelve-ray spark.
fn spark(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: Rgba) {
    for i in 0..12 {
        let a = std::f32::consts::TAU * i as f32 / 12.0 - std::f32::consts::FRAC_PI_2;
        // Uneven rays, like a hand-drawn spark rather than an asterisk.
        let len = [1.0, 0.76, 0.88][i % 3] * r;
        let (dx, dy) = (a.cos(), a.sin());
        c.line((cx, cy), (cx + dx * len, cy + dy * len), 0.1 * r, color);
    }
}

/// An arrow down into a tray, `half` tall either side.
fn update_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, col: Rgba) {
    let t = 0.9 * s;
    let (tip, w) = (cy + half * 0.4, half * 0.45);
    c.line((cx, cy - half), (cx, tip), t, col);
    c.line((cx - w, tip - w), (cx, tip), t, col);
    c.line((cx, tip), (cx + w, tip - w), t, col);
    let (y, x) = (cy + half * 0.9, half * 0.8);
    c.line((cx - x, cy + half * 0.2), (cx - x, y), t, col);
    c.line((cx - x, y), (cx + x, y), t, col);
    c.line((cx + x, y), (cx + x, cy + half * 0.2), t, col);
}

/// The Bluetooth rune: a stem with two arrow heads, `half` tall either side.
fn bluetooth_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, col: Rgba) {
    let (w, t) = (half * 0.5, 0.75 * s);
    let x = cx - w * 0.25;
    let pts = [
        (x - w, cy - half * 0.5),
        (x + w, cy + half * 0.5),
        (x, cy + half),
        (x, cy - half),
        (x + w, cy - half * 0.5),
        (x - w, cy + half * 0.5),
    ];
    for p in pts.windows(2) {
        c.line(p[0], p[1], t, col);
    }
}

/// Four corner brackets: pointing out to enter fullscreen, in to leave it.
fn fullscreen_icon(c: &mut Canvas, cx: f32, cy: f32, half: f32, s: f32, active: bool, color: Rgba) {
    let arm = half * 0.55;
    let t = 0.9 * s;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = (cx + sx * half, cy + sy * half);
        // When active, draw the bracket corner pointing inwards.
        let dir = if active { 1.0 } else { -1.0 };
        let (px, py) = if active {
            (corner.0 - sx * arm, corner.1 - sy * arm)
        } else {
            corner
        };
        c.line((px, py), (px + sx * dir * arm, py), t, color);
        c.line((px, py), (px, py + sy * dir * arm), t, color);
    }
}
