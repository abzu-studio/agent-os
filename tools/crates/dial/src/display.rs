//! Monitors: what Hyprland reports, and each one's mode, scale, adaptive
//! sync and HDR saved as an `hl.monitor` block in the host's `hypr.lua`,
//! which Hyprland loads after its own config.

use std::fs;
use std::io;

pub struct Monitor {
    pub name: String,
    pub about: String,
    /// Current resolution ("3440x1440"), refresh rate and scale.
    pub res: String,
    pub hz: f32,
    pub scale: f32,
    /// The scales it shows sharply at its resolution ([`scales`]).
    pub scales: Vec<f32>,
    /// Resolutions, largest first, each with its refresh rates, fastest first.
    pub modes: Vec<(String, Vec<f32>)>,
    /// Adaptive sync, an index into [`VRR`], and whether the screen has it.
    pub vrr: usize,
    pub vrr_ok: bool,
    /// HDR on, and whether the screen has it.
    pub hdr: bool,
    pub hdr_ok: bool,
    /// Brightness in percent; None when the screen can't be reached.
    pub bright: Option<u8>,
}

/// The usual scale steps; each monitor offers the sharp scale nearest each one.
const STEPS: [f32; 6] = [1.0, 1.25, 1.33, 1.5, 1.75, 2.0];

/// The scales a `w`x`h` screen shows sharply: those that leave a whole number of
/// logical pixels both ways, in the 120ths that Wayland's fractional scaling counts
/// in. Hyprland moves any other to the nearest of these (1.5 on 3440x1440 becomes
/// 1.6), so these are the ones worth offering: the nearest to each usual step.
pub fn scales(res: &str) -> Vec<f32> {
    let (w, h) = res.split_once('x').unwrap_or_default();
    let (w, h) = (
        w.parse::<u32>().unwrap_or(0) * 120,
        h.parse::<u32>().unwrap_or(0) * 120,
    );
    let ok: Vec<u32> = (120..=360)
        .filter(|n| w > 0 && w % n == 0 && h % n == 0)
        .collect();
    let mut v: Vec<f32> = STEPS
        .iter()
        .map(|t| {
            ok.iter()
                .min_by(|a, b| {
                    (**a as f32 - t * 120.0)
                        .abs()
                        .total_cmp(&(**b as f32 - t * 120.0).abs())
                })
                .map_or(*t, |n| *n as f32 / 120.0)
        })
        .collect();
    v.dedup();
    v
}

/// Hyprland's adaptive sync settings, in its order: off, always, fullscreen
/// windows, fullscreen games and videos.
pub const VRR: [&str; 4] = ["Off", "Always", "Fullscreen", "Games"];

/// What the host's block sets for one monitor.
pub struct Rule<'a> {
    pub res: &'a str,
    pub hz: f32,
    pub scale: f32,
    pub vrr: usize,
    pub hdr: bool,
}

impl Monitor {
    pub fn rule(&self) -> Rule<'_> {
        Rule {
            res: &self.res,
            hz: self.hz,
            scale: self.scale,
            vrr: self.vrr,
            hdr: self.hdr,
        }
    }
}

fn host_lua() -> String {
    crate::host::name()
        .map(|h| fs::read_to_string(crate::host::dir(&h).join("hypr.lua")).unwrap_or_default())
        .unwrap_or_default()
}

/// The desktop-wide adaptive sync (`misc.vrr`), for a monitor with no rule of its own.
fn vrr_default() -> usize {
    let j = crate::hypr("j/getoption misc:vrr").unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&j)
        .ok()
        .and_then(|v| v["int"].as_u64())
        .map_or(0, |v| v as usize)
}

pub fn monitors() -> Vec<Monitor> {
    let j = crate::hypr("j/monitors").unwrap_or_default();
    let Ok(serde_json::Value::Array(all)) = serde_json::from_str(&j) else {
        return Vec::new();
    };
    let lua = host_lua();
    let lines: Vec<&str> = lua.lines().collect();
    let mut dflt = None;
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
            let name = s("name");
            let hw = &m["hardwareDetails"];
            let vrr = block(&lines, &name)
                .and_then(|(a, b)| field(&lines[a..=b], "vrr"))
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(|| *dflt.get_or_insert_with(vrr_default));
            Monitor {
                bright: crate::bright::get(&name),
                about: [s("make"), s("model")].join(" ").trim().to_owned(),
                res: format!("{}x{}", m["width"], m["height"]),
                hz: f("refreshRate"),
                scale: f("scale"),
                scales: scales(&format!("{}x{}", m["width"], m["height"])),
                modes,
                vrr: vrr.min(VRR.len() - 1),
                // Older Hyprland has no hardware details: offer adaptive sync anyway.
                vrr_ok: hw["vrrCapable"].as_bool().unwrap_or(true),
                hdr: s("colorManagementPreset") == "hdr",
                hdr_ok: hw["hdr"].as_bool().unwrap_or(false),
                name,
            }
        })
        .collect()
}

/// A rate as Hyprland takes it: "165", "59.94".
pub fn hz(f: f32) -> String {
    num(f, 2)
}

/// `f` with at most `d` decimals and no trailing zeros.
fn num(f: f32, d: usize) -> String {
    let s = format!("{f:.d$}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A scale as shown: "1x", "1.25x".
pub fn scale(f: f32) -> String {
    hz(f) + "x"
}

/// The first and last line of output `name`'s `hl.monitor` block.
fn block(lines: &[&str], name: &str) -> Option<(usize, usize)> {
    let quoted = format!("\"{name}\"");
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_start().starts_with("hl.monitor({") {
            let end = (i..lines.len())
                .find(|&j| lines[j].trim_start().starts_with("})"))
                .unwrap_or(lines.len() - 1);
            if lines[i..=end]
                .iter()
                .any(|l| l.trim_start().starts_with("output") && l.contains(&quoted))
            {
                return Some((i, end));
            }
            i = end;
        }
        i += 1;
    }
    None
}

/// A `key = value` line's value in a block.
fn field<'a>(lines: &[&'a str], key: &str) -> Option<&'a str> {
    lines.iter().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_end_matches(',').trim_matches('"'))
    })
}

/// `lua` with output `name`'s `hl.monitor` block replaced by `block`, or
/// `block` added at the end.
fn put(lua: &str, name: &str, new: &str) -> String {
    let lines: Vec<&str> = lua.lines().collect();
    if let Some((a, b)) = block(&lines, name) {
        let mut out: Vec<&str> = lines[..a].to_vec();
        out.push(new);
        out.extend(&lines[b + 1..]);
        return out.join("\n") + "\n";
    }
    let mut out = lua.trim_end().to_owned();
    if !out.is_empty() {
        out += "\n\n";
    }
    out + new + "\n"
}

/// Save monitor `name`'s rule to the host and reload Hyprland.
pub fn set(name: &str, r: &Rule) -> io::Result<()> {
    let file = crate::host::dir(&crate::host::ensure()?).join("hypr.lua");
    let mut block = format!(
        "hl.monitor({{\n    output   = \"{name}\",\n    mode     = \"{}@{}\",\n    position = \"auto\",\n    scale    = {},\n    vrr      = {},\n",
        r.res,
        hz(r.hz),
        num(r.scale, 4),
        r.vrr
    );
    if r.hdr {
        block += "    cm       = \"hdr\",\n    bitdepth = 10,\n";
    }
    block += "})";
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
        assert_eq!(num(4.0 / 3.0, 4), "1.3333");
    }

    #[test]
    fn sharp() {
        assert_eq!(
            scales("3440x1440"),
            [1.0, 1.25, 4.0 / 3.0, 1.6, 5.0 / 3.0, 2.0]
        );
        assert_eq!(
            scales("3840x2160"),
            [1.0, 1.25, 4.0 / 3.0, 1.5, 5.0 / 3.0, 2.0]
        );
        assert_eq!(
            scales("1920x1080"),
            [1.0, 1.25, 4.0 / 3.0, 1.5, 5.0 / 3.0, 2.0]
        );
    }

    #[test]
    fn blocks() {
        let lua = "-- wide\nhl.monitor({\n    output   = \"DP-2\",\n    mode     = \"3440x1440@165\",\n})\nhl.monitor({\n    output = \"HDMI-A-1\",\n})\n";
        let b = "hl.monitor({\n    output   = \"DP-2\",\n})";
        assert_eq!(
            put(lua, "DP-2", b),
            "-- wide\nhl.monitor({\n    output   = \"DP-2\",\n})\nhl.monitor({\n    output = \"HDMI-A-1\",\n})\n"
        );
        assert_eq!(put("", "X", "B"), "B\n");
        assert_eq!(put("a\n", "X", "B"), "a\n\nB\n");
        let l: Vec<&str> = lua.lines().collect();
        let (a, b) = block(&l, "DP-2").unwrap();
        assert_eq!(field(&l[a..=b], "mode"), Some("3440x1440@165"));
        assert_eq!(field(&l[a..=b], "vrr"), None);
    }
}
