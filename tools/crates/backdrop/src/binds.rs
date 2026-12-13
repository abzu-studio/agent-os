//! Read `hyprctl binds` (plain text, over the request socket) and condense it
//! into the short, grouped rows the wallpaper shows.
//!
//! Condensing rules, all generic so new binds land in the right place:
//! - binds on digit keys with the same mods, dispatcher and description stem
//!   ("Go to workspace 1".."10") become one row: `1 … 0`, "Go to workspace 1-10"
//! - arrow-key binds with the same mods and dispatcher become one row: `← → ↑ ↓`
//! - binds with the same mods and description ("Play / pause" on two keys)
//!   share a row

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Bind {
    pub mods: u32,
    pub key: String,
    pub desc: String,
    pub disp: String,
    pub submap: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Chips, left to right: modifiers then the key(s).
    pub chips: Vec<String>,
    pub desc: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub title: &'static str,
    pub rows: Vec<Row>,
}

pub fn parse(text: &str) -> Vec<Bind> {
    let mut out = Vec::new();
    let mut cur: Option<Bind> = None;
    for line in text.lines() {
        if line.starts_with("bind") {
            out.extend(cur.take());
            cur = Some(Bind::default());
            continue;
        }
        let Some(b) = cur.as_mut() else { continue };
        let Some((k, v)) = line.trim_start().split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k {
            "modmask" => b.mods = v.parse().unwrap_or(0),
            "key" => b.key = v.into(),
            // Keycode binds (`code:NN`) report an empty key.
            "keycode" if b.key.is_empty() && v != "0" => b.key = format!("code:{v}"),
            "submap" => b.submap = v.into(),
            "description" => b.desc = v.into(),
            "dispatcher" => {
                b.disp = v
                    .trim_start_matches("HL.Dispatcher(")
                    .trim_end_matches(')')
                    .into()
            }
            _ => {}
        }
    }
    out.extend(cur);
    out
}

pub fn mod_chips(m: u32) -> Vec<String> {
    [(64, "Super"), (4, "Ctrl"), (8, "Alt"), (1, "Shift")]
        .iter()
        .filter(|(bit, _)| m & bit != 0)
        .map(|(_, s)| (*s).to_owned())
        .collect()
}

pub fn key_label(k: &str) -> String {
    let named = match k {
        "mouse:272" => "LMB",
        "mouse:273" => "RMB",
        "mouse:274" => "MMB",
        "mouse_down" => "Scroll ↓",
        "mouse_up" => "Scroll ↑",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "XF86AudioRaiseVolume" => "Vol +",
        "XF86AudioLowerVolume" => "Vol −",
        "XF86AudioMute" => "Mute",
        "XF86AudioMicMute" => "Mic mute",
        "XF86MonBrightnessUp" => "Bright +",
        "XF86MonBrightnessDown" => "Bright −",
        "XF86AudioNext" => "Next",
        "XF86AudioPrev" => "Prev",
        "XF86AudioPlay" => "Play",
        "XF86AudioPause" => "Pause",
        "Return" => "Enter",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    let k = k.strip_prefix("XF86").unwrap_or(k);
    let mut c = k.chars();
    match c.next() {
        Some(f) if k.chars().count() == 1 => f.to_uppercase().collect(),
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn is_digit_key(k: &str) -> bool {
    k.len() == 1 && k.as_bytes()[0].is_ascii_digit()
}

fn is_arrow(k: &str) -> bool {
    matches!(k, "left" | "right" | "up" | "down")
}

/// "Go to workspace 10" -> ("Go to workspace", Some(10))
fn split_num(desc: &str) -> (&str, Option<u32>) {
    match desc.rsplit_once(' ') {
        Some((stem, n)) if n.parse::<u32>().is_ok() => (stem, n.parse().ok()),
        _ => (desc, None),
    }
}

/// "Focus left" -> "Focus"
fn drop_last_word(desc: &str) -> &str {
    desc.rsplit_once(' ').map_or(desc, |(s, _)| s)
}

#[derive(PartialEq)]
enum Kind {
    Digits,
    Arrows,
    Plain,
}

struct Acc {
    kind: Kind,
    mods: u32,
    disp: String,
    stem: String,
    keys: Vec<String>,
    nums: Vec<u32>,
    group: usize,
}

const TITLES: [&str; 4] = ["Apps", "Windows", "Workspaces", "Media keys"];

fn group_of(b: &Bind) -> usize {
    let d = b.desc.to_ascii_lowercase();
    if b.key.starts_with("XF86") {
        3
    } else if d.contains("workspace") || d.contains("scratchpad") || b.disp == "toggle_special" {
        2
    } else if b.disp == "exec_cmd" {
        0
    } else {
        1
    }
}

pub fn condense(binds: &[Bind]) -> Vec<Group> {
    let mut acc: Vec<Acc> = Vec::new();
    // Lid and tablet-mode switches are not keys anyone presses.
    for b in binds.iter().filter(|b| !b.key.starts_with("switch:")) {
        let mut desc = if b.desc.is_empty() {
            format!("({})", b.disp)
        } else {
            b.desc.clone()
        };
        if !b.submap.is_empty() {
            desc = format!("{desc} [{}]", b.submap);
        }
        let (kind, stem, num) = if is_digit_key(&b.key) {
            let (s, n) = split_num(&desc);
            (Kind::Digits, s.to_owned(), n)
        } else if is_arrow(&b.key) {
            (Kind::Arrows, drop_last_word(&desc).to_owned(), None)
        } else {
            (Kind::Plain, desc.clone(), None)
        };
        let found = acc.iter_mut().find(|a| {
            a.kind == kind
                && a.mods == b.mods
                && a.stem == stem
                && (kind == Kind::Plain || a.disp == b.disp)
        });
        match found {
            Some(a) => {
                let k = key_label(&b.key);
                if !a.keys.contains(&k) {
                    a.keys.push(k);
                }
                a.nums.extend(num);
            }
            None => acc.push(Acc {
                kind,
                mods: b.mods,
                disp: b.disp.clone(),
                stem,
                keys: vec![key_label(&b.key)],
                nums: num.into_iter().collect(),
                group: group_of(b),
            }),
        }
    }

    let mut groups: Vec<Group> = TITLES
        .iter()
        .map(|t| Group {
            title: t,
            rows: Vec::new(),
        })
        .collect();
    for a in acc {
        let mut chips = mod_chips(a.mods);
        let mut desc = a.stem.clone();
        match a.kind {
            Kind::Digits if a.keys.len() > 2 => {
                chips.push(format!("{} … {}", a.keys[0], a.keys[a.keys.len() - 1]));
                if let (Some(lo), Some(hi)) = (a.nums.iter().min(), a.nums.iter().max()) {
                    desc = format!("{desc} {lo}–{hi}");
                }
            }
            Kind::Digits => {
                chips.push(a.keys.join(" / "));
                if a.nums.len() == 1 {
                    desc = format!("{desc} {}", a.nums[0]);
                }
            }
            Kind::Arrows if a.keys.len() == 1 => {
                chips.push(a.keys[0].clone());
                desc = format!("{desc} {}", arrow_word(&a.keys[0]));
            }
            Kind::Arrows => chips.push(a.keys.join(" ")),
            Kind::Plain => chips.push(a.keys.join(" / ")),
        }
        groups[a.group].rows.push(Row { chips, desc });
    }
    groups.retain(|g| !g.rows.is_empty());
    groups
}

fn arrow_word(a: &str) -> &'static str {
    match a {
        "←" => "left",
        "→" => "right",
        "↑" => "up",
        _ => "down",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "bind\n\tflags: \n\tmodmask: 64\n\tsubmap: \n\tkey: Q\n\tkeycode: 0\n\tcatchall: false\n\tdescription: Open terminal\n\tdispatcher: HL.Dispatcher(exec_cmd)\n\targ: 7\n\n\
bind\n\tmodmask: 64\n\tkey: 1\n\tdescription: Go to workspace 1\n\tdispatcher: HL.Dispatcher(focus)\n\n\
bind\n\tmodmask: 65\n\tkey: 1\n\tdescription: Move window to workspace 1\n\tdispatcher: HL.Dispatcher(move)\n\n\
bind\n\tmodmask: 64\n\tkey: 2\n\tdescription: Go to workspace 2\n\tdispatcher: HL.Dispatcher(focus)\n\n\
bind\n\tmodmask: 64\n\tkey: 0\n\tdescription: Go to workspace 10\n\tdispatcher: HL.Dispatcher(focus)\n\n\
bind\n\tmodmask: 64\n\tkey: left\n\tdescription: Focus left\n\tdispatcher: HL.Dispatcher(focus)\n\n\
bind\n\tmodmask: 64\n\tkey: right\n\tdescription: Focus right\n\tdispatcher: HL.Dispatcher(focus)\n\n\
bind\n\tmodmask: 0\n\tkey: XF86AudioPause\n\tdescription: Play / pause\n\tdispatcher: HL.Dispatcher(exec_cmd)\n\n\
bind\n\tmodmask: 0\n\tkey: XF86AudioPlay\n\tdescription: Play / pause\n\tdispatcher: HL.Dispatcher(exec_cmd)\n";

    #[test]
    fn parses_and_condenses() {
        let b = parse(SAMPLE);
        assert_eq!(b.len(), 9);
        assert_eq!(b[0].disp, "exec_cmd");
        let g = condense(&b);
        let titles: Vec<_> = g.iter().map(|g| g.title).collect();
        assert_eq!(titles, ["Apps", "Windows", "Workspaces", "Media keys"]);
        let ws = &g[2].rows;
        assert_eq!(ws[0].chips, ["Super", "1 … 0"]);
        assert_eq!(ws[0].desc, "Go to workspace 1–10");
        assert_eq!(ws[1].chips, ["Super", "Shift", "1"]);
        assert_eq!(ws[1].desc, "Move window to workspace 1");
        assert_eq!(g[1].rows[0].chips, ["Super", "← →"]);
        assert_eq!(g[1].rows[0].desc, "Focus");
        assert_eq!(g[3].rows[0].chips, ["Pause / Play"]);
    }
}
