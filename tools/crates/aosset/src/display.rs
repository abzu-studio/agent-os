//! Monitors: what Hyprland reports, and each one's mode and scale saved as
//! an `hl.monitor` block in the host's `hypr.lua`, which Hyprland loads
//! after its own config.

use std::fs;
use std::io;

pub struct Monitor {
    pub name: String,
    pub about: String,
    /// Current resolution ("3440x1440"), refresh rate and scale.
    pub res: String,
    pub hz: f32,
    pub scale: f32,
    /// Resolutions, largest first, each with its refresh rates, fastest first.
    pub modes: Vec<(String, Vec<f32>)>,
}

pub const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

pub fn monitors() -> Vec<Monitor> {
    let j = crate::hypr("j/monitors").unwrap_or_default();
    let Ok(serde_json::Value::Array(all)) = serde_json::from_str(&j) else {
        return Vec::new();
    };
    all.iter()
        .map(|m| {
            let s = |k: &str| m[k].as_str().unwrap_or_default().to_owned();
            let f = |k: &str| m[k].as_f64().unwrap_or_default() as f32;
            let mut modes: Vec<(String, Vec<f32>)> = Vec::new();
            for x in m["availableModes"].as_array().into_iter().flatten() {
                let Some((res, hz)) = x.as_str().and_then(|x| x.split_once('@')) else {
                    continue;
                };
                let hz: f32 = hz.trim_end_matches("Hz").parse().unwrap_or(0.0);
                match modes.iter_mut().find(|(r, _)| r == res) {
                    Some((_, v)) => v.push(hz),
                    None => modes.push((res.into(), vec![hz])),
                }
            }
            let px = |r: &str| {
                let (w, h) = r.split_once('x').unwrap_or_default();
                w.parse::<u32>().unwrap_or(0) * h.parse::<u32>().unwrap_or(0)
            };
            modes.sort_by_key(|(r, _)| std::cmp::Reverse(px(r)));
            for (_, v) in &mut modes {
                v.sort_by(|a, b| b.total_cmp(a));
                v.dedup_by(|a, b| (*a - *b).abs() < 0.5);
            }
            Monitor {
                name: s("name"),
                about: [s("make"), s("model")].join(" ").trim().to_owned(),
                res: format!("{}x{}", m["width"], m["height"]),
                hz: f("refreshRate"),
                scale: f("scale"),
                modes,
            }
        })
        .collect()
}

/// A rate as Hyprland takes it: "165", "59.94".
pub fn hz(f: f32) -> String {
    let s = format!("{f:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A scale as shown: "1x", "1.25x".
pub fn scale(f: f32) -> String {
    hz(f) + "x"
}

/// `lua` with output `name`'s `hl.monitor` block replaced by `block`, or
/// `block` added at the end.
fn put(lua: &str, name: &str, block: &str) -> String {
    let lines: Vec<&str> = lua.lines().collect();
    let quoted = format!("\"{name}\"");
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_start().starts_with("hl.monitor({") {
            let end = (i..lines.len())
                .find(|&j| lines[j].trim_start().starts_with("})"))
                .unwrap_or(lines.len() - 1);
            let ours = lines[i..=end]
                .iter()
                .any(|l| l.trim_start().starts_with("output") && l.contains(&quoted));
            if ours {
                let mut out = lines[..i].join("\n");
                if i > 0 {
                    out.push('\n');
                }
                out += block;
                for l in &lines[end + 1..] {
                    out.push('\n');
                    out += l;
                }
                return out + "\n";
            }
            i = end;
        }
        i += 1;
    }
    let mut out = lua.trim_end().to_owned();
    if !out.is_empty() {
        out += "\n\n";
    }
    out + block + "\n"
}

/// Save monitor `name`'s mode and scale to the host and reload Hyprland.
pub fn set(name: &str, res: &str, rate: f32, s: f32) -> io::Result<()> {
    let file = crate::host::dir(&crate::host::ensure()?).join("hypr.lua");
    let block = format!(
        "hl.monitor({{\n    output   = \"{name}\",\n    mode     = \"{res}@{}\",\n    position = \"auto\",\n    scale    = {},\n}})",
        hz(rate),
        hz(s)
    );
    let old = fs::read_to_string(&file).unwrap_or_default();
    fs::write(&file, put(&old, name, &block))?;
    // Hyprland loads the host's file from this list (written by install.sh).
    let list = crate::aos().join("hypr-layers");
    let f = fs::canonicalize(&file)?;
    let f = f.to_string_lossy();
    let l = fs::read_to_string(&list).unwrap_or_default();
    if !l.lines().any(|x| x == f) {
        fs::write(&list, format!("{l}{f}\n"))?;
    }
    crate::hypr("reload").map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates() {
        assert_eq!(hz(165.0), "165");
        assert_eq!(hz(59.94), "59.94");
        assert_eq!(scale(1.25), "1.25x");
    }

    #[test]
    fn block() {
        let lua = "-- wide\nhl.monitor({\n    output   = \"DP-2\",\n    mode     = \"3440x1440@165\",\n})\nhl.monitor({\n    output = \"HDMI-A-1\",\n})\n";
        let b = "hl.monitor({\n    output   = \"DP-2\",\n})";
        assert_eq!(
            put(lua, "DP-2", b),
            "-- wide\nhl.monitor({\n    output   = \"DP-2\",\n})\nhl.monitor({\n    output = \"HDMI-A-1\",\n})\n"
        );
        assert_eq!(put("", "X", "B"), "B\n");
        assert_eq!(put("a\n", "X", "B"), "a\n\nB\n");
    }
}
