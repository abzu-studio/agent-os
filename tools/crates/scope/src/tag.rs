//! What your words point at, tagged as you say them: open windows, monitors,
//! workspaces and the desktop's own parts (sound, Bluetooth, media, system,
//! theme). Matched on this machine against a snapshot taken at the key press,
//! so a tag only names something that is really there, and a window you can
//! see is marked where it stands.

use crate::hypr;
use crate::view::{self, Rect};

/// A word and what it points at: kind ("WINDOW") and detail ("Brave · GitHub"),
/// and where that is on the screen voice is on, if it shows there.
#[derive(Clone, PartialEq, Debug)]
pub struct Word {
    pub text: String,
    pub tag: Option<(String, String)>,
    pub at: Option<Rect>,
}

pub struct Vocab {
    /// (lowercase app, class, title, where it shows)
    windows: Vec<(String, String, String, Option<Rect>)>,
    /// Names, left to right.
    monitors: Vec<String>,
    /// The monitor voice opens on.
    pub home: Option<Rect>,
    /// The focused window, where it shows: what the agent takes "this" to mean.
    pub focus: Option<(String, Rect)>,
}

const KINDS: [(&str, &[&str]); 5] = [
    (
        "AUDIO",
        &[
            "volume", "louder", "quieter", "softer", "mute", "unmute", "sound", "audio", "volumen",
            "sonido", "silencio",
        ],
    ),
    (
        "BLUETOOTH",
        &[
            "bluetooth",
            "headphones",
            "headset",
            "earbuds",
            "airpods",
            "speaker",
            "auriculares",
            "audífonos",
            "bocina",
        ],
    ),
    (
        "MEDIA",
        &[
            "song", "music", "track", "playing", "pause", "skip", "spotify", "canción", "música",
            "pausa",
        ],
    ),
    (
        "SYSTEM",
        &[
            "cpu",
            "memory",
            "ram",
            "processes",
            "slow",
            "load",
            "procesador",
            "memoria",
        ],
    ),
    (
        "THEME",
        &["theme", "dark", "light", "tema", "oscuro", "claro"],
    ),
];

const SIDES: [(&str, usize); 6] = [
    ("left", 0),
    ("izquierda", 0),
    ("right", 1),
    ("derecha", 1),
    ("main", 2),
    ("principal", 2),
];

const NUMS: [&str; 10] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];

impl Vocab {
    pub fn load() -> Vocab {
        let mut mons = view::mons();
        mons.sort_by(|a, b| a.r.x.total_cmp(&b.r.x));
        let home = mons.iter().find(|m| m.on);
        // Where a window shows on the home monitor, if its workspace is up there.
        let shown = |w: &serde_json::Value| {
            home.filter(|m| w["workspace"]["id"].as_i64() == Some(m.ws))
                .map(|m| view::rect(w, "at", "size").local(&m.r))
        };
        let c = hypr::json("clients");
        let windows = c
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["mapped"].as_bool().unwrap_or(true))
            .map(|w| {
                let class = w["class"].as_str().unwrap_or("").to_string();
                (
                    app(&class).to_lowercase(),
                    class,
                    w["title"].as_str().unwrap_or("").trim().to_string(),
                    shown(w),
                )
            })
            .filter(|w| w.0.len() > 2)
            .collect();
        let a = hypr::json("activewindow");
        let focus = shown(&a).map(|r| {
            (
                name(
                    a["class"].as_str().unwrap_or(""),
                    a["title"].as_str().unwrap_or(""),
                    "  ",
                ),
                r,
            )
        });
        Vocab {
            windows,
            home: home.map(|m| m.r),
            monitors: mons.into_iter().map(|m| m.name).collect(),
            focus,
        }
    }

    /// Words of `text` with their tags.
    pub fn tag(&self, text: &str) -> Vec<Word> {
        let ws: Vec<&str> = text.split_whitespace().collect();
        let low: Vec<String> = ws
            .iter()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .collect();
        let mut out: Vec<Word> = Vec::with_capacity(ws.len());
        let mut i = 0;
        while i < ws.len() {
            let w = low[i].as_str();
            let next = low.get(i + 1).map(String::as_str).unwrap_or("");
            let mut word = Word {
                text: ws[i].to_string(),
                tag: None,
                at: None,
            };
            if let Some(win) = self
                .windows
                .iter()
                .find(|x| x.0 == w || (w.len() > 3 && x.0.starts_with(w)))
            {
                word.tag = Some(("WINDOW".into(), name(&win.1, &win.2, " · ")));
                word.at = win.3;
            } else if let Some(&(_, side)) = SIDES.iter().find(|s| s.0 == w)
                && ["monitor", "screen", "display", "monitor.", "pantalla"].contains(&next)
                && !self.monitors.is_empty()
            {
                let m = match side {
                    0 => self.monitors.first(),
                    1 => self.monitors.last(),
                    _ => self.monitors.get(self.monitors.len() / 2),
                };
                word.text = format!("{} {}", ws[i], ws[i + 1]);
                word.tag = m.map(|m| ("DISPLAY".into(), m.clone()));
                i += 1;
            } else if ["workspace", "escritorio"].contains(&w) && !next.is_empty() {
                let n = next
                    .parse::<usize>()
                    .ok()
                    .or_else(|| NUMS.iter().position(|x| *x == next).map(|p| p + 1));
                if let Some(n) = n {
                    word.text = format!("{} {}", ws[i], ws[i + 1]);
                    word.tag = Some(("WORKSPACE".into(), n.to_string()));
                    i += 1;
                }
            } else if let Some((k, _)) = KINDS.iter().find(|k| k.1.contains(&w)) {
                word.tag = Some((k.to_string(), String::new()));
            }
            out.push(word);
            i += 1;
        }
        out
    }
}

/// The app of a window class: the last part of one like `org.example.App`.
pub fn app(class: &str) -> &str {
    class.rsplit('.').next().unwrap_or(class)
}

/// A window by name: its app, then its title unless that only repeats the app.
fn name(class: &str, title: &str, sep: &str) -> String {
    let app = app(class);
    if title.is_empty() || title.eq_ignore_ascii_case(app) {
        app.into()
    } else {
        format!("{app}{sep}{}", short(title, 24))
    }
}

/// `s` cut to `n` characters with an ellipsis.
pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}
