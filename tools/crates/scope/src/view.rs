//! What the screen shows while the agent acts: the thing it acts on, live.
//! Each tool has its view, filled from the real thing (Hyprland, PipeWire,
//! BlueZ, the media players, /proc) and read again while it changes; any
//! other tool shows the plan. Reads run on short threads, off the drawing loop.

use crate::hypr;
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plan,
    Map,
    Level,
    Media,
    Radar,
    Procs,
    /// What the agent chose to draw for its answer.
    Show,
}

impl Kind {
    /// The view for a tool ("mcp__aos__window" or just "window").
    pub fn of(tool: &str) -> Kind {
        match tool.rsplit("__").next().unwrap_or(tool) {
            "window" | "windows" | "workspace" | "launch" => Kind::Map,
            "volume" => Kind::Level,
            "media" => Kind::Media,
            "bluetooth" => Kind::Radar,
            "system" => Kind::Procs,
            _ => Kind::Plan,
        }
    }

    /// How often its view is read again while shown.
    pub fn every(self) -> Duration {
        Duration::from_millis(match self {
            Kind::Map => 120,
            Kind::Level => 150,
            _ => 450,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// This rect as seen from `home`'s corner.
    pub fn local(self, home: &Rect) -> Rect {
        Rect {
            x: self.x - home.x,
            y: self.y - home.y,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mon {
    pub name: String,
    pub r: Rect,
    pub ws: i64,
    /// The focused one: where voice opens.
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub addr: String,
    pub class: String,
    pub r: Rect,
    pub ws: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dev {
    pub name: String,
    pub rssi: Option<i16>,
    pub paired: bool,
    pub connected: bool,
}

/// A fresh reading of a view.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Map(Vec<Mon>, Vec<Win>, String),
    /// Level 0..1.5 and muted.
    Level(f32, bool),
    /// Title, artist, playing.
    Media(String, String, bool),
    Radar(bool, Vec<Dev>),
    /// Busiest programs: name and share of the whole machine (0..1).
    Procs(Vec<(String, f32)>),
    /// The agent's own picture of its answer: a drawing by name with what
    /// follows the name, the key figure, its caption, and numbers to compare.
    Show {
        glyph: (String, String),
        value: String,
        label: String,
        items: Vec<(String, f32)>,
    },
}

/// The picture a tag of the answer asks for, if it is one:
/// `drawing|figure|caption|a=1,b=2`, every part optional, cut to what the
/// screen can hold. None when nothing in it can be shown.
pub fn cue(cue: &str) -> Option<Data> {
    let mut part = cue.split('|').map(str::trim);
    let mut text = |n: usize| {
        part.next()
            .unwrap_or("")
            .chars()
            .take(n)
            .collect::<String>()
    };
    let glyph = text(24);
    let (name, arg) = glyph.split_once(' ').unwrap_or((&glyph, ""));
    let name = name.to_lowercase();
    let known = name == "window" || !crate::glyph::draw(&name, arg, 0.0).is_empty();
    let (value, label) = (text(12), text(40));
    let items: Vec<(String, f32)> = part
        .next()
        .unwrap_or("")
        .split(',')
        .filter_map(|i| {
            let (k, v) = i.split_once('=')?;
            Some((k.trim().chars().take(18).collect(), v.trim().parse().ok()?))
        })
        .take(6)
        .collect();
    if !known && value.is_empty() && label.is_empty() && items.is_empty() {
        return None;
    }
    let glyph = if known {
        (name, arg.trim().into())
    } else {
        Default::default()
    };
    Some(Data::Show {
        glyph,
        value,
        label,
        items,
    })
}

/// Read `kind` now (blocking: call off the drawing thread). `arg` is the tool's
/// input, for what it targets.
pub fn read(kind: Kind, arg: &Value) -> Option<Data> {
    Some(match kind {
        Kind::Plan | Kind::Show => return None,
        Kind::Map => map(arg["match"].as_str().unwrap_or("")),
        Kind::Level => {
            let dev = if arg["device"] == "mic" {
                "@DEFAULT_AUDIO_SOURCE@"
            } else {
                "@DEFAULT_AUDIO_SINK@"
            };
            let o = std::process::Command::new("wpctl")
                .args(["get-volume", dev])
                .output()
                .ok()?;
            let s = String::from_utf8_lossy(&o.stdout);
            let v = s.split_whitespace().nth(1)?.parse().ok()?;
            Data::Level(v, s.contains("MUTED"))
        }
        Kind::Media => {
            let bin = std::path::Path::new(&std::env::var_os("HOME")?).join(".local/bin/glance");
            let o = std::process::Command::new(bin)
                .arg("--status")
                .output()
                .ok()?;
            // "Mpris spotify [playing] Title - Artist (12s/200s)"
            let s = String::from_utf8_lossy(&o.stdout);
            let l = s
                .lines()
                .find(|l| l.contains("[playing]"))
                .or_else(|| s.lines().next())?;
            let rest = l.split_once("] ")?.1;
            let rest = rest.rsplit_once(" (").map_or(rest, |r| r.0);
            let (t, a) = rest.split_once(" - ").unwrap_or((rest, ""));
            Data::Media(t.trim().into(), a.trim().into(), l.contains("[playing]"))
        }
        Kind::Radar => {
            use pair::{bluez, dbus::Bus};
            let mut bus = Bus::system().ok()?;
            let bt = bluez::Bt::load(&mut bus).ok()?;
            let on = bt.adapter.as_ref().is_some_and(|a| a.powered);
            Data::Radar(
                on,
                bt.devs
                    .iter()
                    .filter(|d| d.paired || d.rssi.is_some())
                    .take(8)
                    .map(|d| Dev {
                        name: d.label().to_string(),
                        rssi: d.rssi,
                        paired: d.paired,
                        connected: d.connected,
                    })
                    .collect(),
            )
        }
        Kind::Procs => Data::Procs(procs()),
    })
}

pub fn rect(v: &Value, at: &str, size: &str) -> Rect {
    let n = |k: &str, i: usize| v[k][i].as_f64().unwrap_or(0.0) as f32;
    Rect {
        x: n(at, 0),
        y: n(at, 1),
        w: n(size, 0),
        h: n(size, 1),
    }
}

/// The monitors, in logical pixels.
pub fn mons() -> Vec<Mon> {
    hypr::json("monitors")
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let s = m["scale"].as_f64().unwrap_or(1.0) as f32;
            let f = |k: &str| m[k].as_f64().unwrap_or(0.0) as f32;
            // Transformed 90/270: width and height swap.
            let rot = m["transform"].as_i64().unwrap_or(0) % 2 == 1;
            let (w, h) = (f("width") / s, f("height") / s);
            Mon {
                name: m["name"].as_str().unwrap_or("").into(),
                r: Rect {
                    x: f("x"),
                    y: f("y"),
                    w: if rot { h } else { w },
                    h: if rot { w } else { h },
                },
                ws: m["activeWorkspace"]["id"].as_i64().unwrap_or(0),
                on: m["focused"].as_bool() == Some(true),
            }
        })
        .collect()
}

fn map(target: &str) -> Data {
    let mons = mons();
    let q = target.to_lowercase();
    let mut focus = hypr::json("activewindow")["address"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let wins: Vec<Win> = hypr::json("clients")
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| {
            w["mapped"].as_bool().unwrap_or(true) && !w["hidden"].as_bool().unwrap_or(false)
        })
        .map(|w| Win {
            addr: w["address"].as_str().unwrap_or("").into(),
            class: w["class"].as_str().unwrap_or("").into(),
            r: rect(w, "at", "size"),
            ws: w["workspace"]["id"].as_i64().unwrap_or(0),
        })
        .collect();
    if !q.is_empty() {
        // The best match: the app by its name, then by its class, then a title;
        // among equals, one on a workspace that is showing.
        let c = hypr::json("clients");
        let rank = |w: &Value| {
            let has = |k: &str| w[k].as_str().unwrap_or("").to_lowercase().contains(&q);
            let class = w["class"].as_str().unwrap_or("");
            let by = if crate::tag::app(class).to_lowercase() == q {
                0
            } else if has("class") || has("initialClass") {
                1
            } else if has("title") {
                2
            } else {
                return None;
            };
            let shown = mons
                .iter()
                .any(|m| Some(m.ws) == w["workspace"]["id"].as_i64());
            Some((by, !shown))
        };
        if let Some(w) = c
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| rank(w).is_some())
            .min_by_key(|w| rank(w))
        {
            focus = w["address"].as_str().unwrap_or("").into();
        }
    }
    Data::Map(mons, wins, focus)
}

/// The busiest programs over a third of a second, by name, as a share of all cores.
fn procs() -> Vec<(String, f32)> {
    fn sample() -> std::collections::HashMap<String, u64> {
        let mut m = std::collections::HashMap::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(s) = std::fs::read_to_string(e.path().join("stat")) else {
                continue;
            };
            let Some((name, rest)) = s.split_once(" (").and_then(|(_, r)| r.rsplit_once(") "))
            else {
                continue;
            };
            let f: Vec<&str> = rest.split(' ').collect();
            let t = f.get(11).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)
                + f.get(12).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            *m.entry(name.to_string()).or_default() += t;
        }
        m
    }
    let a = sample();
    std::thread::sleep(Duration::from_millis(330));
    let b = sample();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
    let mut v: Vec<(String, f32)> = b
        .iter()
        .map(|(k, t)| {
            (
                k.clone(),
                (t - a.get(k).copied().unwrap_or(*t).min(*t)) as f32 / (0.33 * 100.0 * cores),
            )
        })
        .collect();
    v.sort_by(|x, y| y.1.total_cmp(&x.1));
    v.truncate(4);
    v
}
