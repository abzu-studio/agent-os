//! Themes: the ones in the repo's `themes/`, the active one, light/dark and
//! its schedule. Switching goes through `scripts/theme` and `scripts/daynight`,
//! the same path as the picker (Super+Ctrl+T) and the bar's sun/moon.

use std::fs;
use std::io;

pub struct Theme {
    pub name: String,
    pub light: bool,
    /// Background, foreground, accent: the swatch.
    pub bg: u32,
    pub fg: u32,
    pub accent: u32,
}

/// "tokyo-night" as "Tokyo Night", "agent-os-light" as "Agent OS Light".
pub fn title(name: &str) -> String {
    name.split('-')
        .map(|w| match w {
            "os" => "OS".into(),
            w => w[..1].to_uppercase() + &w[1..],
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn list() -> Vec<Theme> {
    let mut v: Vec<Theme> = fs::read_dir(crate::repo().join("themes"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let c = fs::read_to_string(e.path().join("colors.toml")).ok()?;
            let get = |k: &str| {
                c.lines()
                    .filter_map(|l| l.split_once('='))
                    .find(|(a, _)| a.trim() == k)
                    .map(|(_, v)| v.trim().trim_matches('"').to_owned())
                    .unwrap_or_default()
            };
            let hex =
                |k: &str| u32::from_str_radix(get(k).trim_start_matches('#'), 16).unwrap_or(0);
            Some(Theme {
                name: e.file_name().to_string_lossy().into_owned(),
                light: get("mode") == "light",
                bg: hex("background"),
                fg: hex("foreground"),
                accent: hex("accent"),
            })
        })
        .collect();
    v.sort_by(|a, b| (a.light, &a.name).cmp(&(b.light, &b.name)));
    v
}

/// The active theme's name.
pub fn current() -> String {
    fs::read_link(crate::aos().join("theme"))
        .ok()
        .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

pub fn set(name: &str) -> io::Result<()> {
    let s = crate::repo().join("scripts/theme");
    crate::exec(&format!(
        "{} {}",
        crate::sh(&s.to_string_lossy()),
        crate::sh(name)
    ))
}

/// Flip light and dark; held until the next scheduled switch.
pub fn toggle() -> io::Result<()> {
    let s = crate::repo().join("scripts/daynight");
    crate::exec(&format!("{} toggle", crate::sh(&s.to_string_lossy())))
}

/// The wallpaper shows the keybinds (`keys` in ~/.config/agent-os/wallpaper),
/// else Depth. backdrop watches the file and redraws on a write.
pub fn wall() -> bool {
    fs::read_to_string(crate::aos().join("wallpaper")).is_ok_and(|s| s.trim() == "keys")
}

pub fn set_wall(keys: bool) -> io::Result<()> {
    fs::write(
        crate::aos().join("wallpaper"),
        if keys { "keys\n" } else { "depth\n" },
    )
}

fn user_conf() -> std::path::PathBuf {
    crate::aos().join("daynight.conf")
}

/// Light by day and dark by night (`AUTO` in daynight.conf).
pub fn auto() -> bool {
    let line = |f: &str| {
        fs::read_to_string(f)
            .unwrap_or_default()
            .lines()
            .rev()
            .find_map(|l| l.trim().strip_prefix("AUTO=").map(|v| v.trim() == "1"))
    };
    let distro = crate::repo().join("themes/daynight.conf");
    line(&user_conf().to_string_lossy())
        .or_else(|| line(&distro.to_string_lossy()))
        .unwrap_or(true)
}

/// Turn the schedule on or off; on, the mode follows the clock right away.
pub fn set_auto(on: bool) -> io::Result<()> {
    let f = user_conf();
    let old = fs::read_to_string(&f).unwrap_or_default();
    let mut s: String = old
        .lines()
        .filter(|l| !l.trim().starts_with("AUTO="))
        .map(|l| format!("{l}\n"))
        .collect();
    s += &format!("AUTO={}\n", on as u8);
    fs::write(&f, s)?;
    if on {
        let _ = fs::remove_file(crate::aos().join("daynight-hold"));
        let d = crate::repo().join("scripts/daynight");
        crate::exec(&crate::sh(&d.to_string_lossy()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn titles() {
        assert_eq!(super::title("agent-os-light"), "Agent OS Light");
        assert_eq!(super::title("rose-pine"), "Rose Pine");
    }
}
