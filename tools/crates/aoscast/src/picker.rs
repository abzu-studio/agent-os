//! The screen-share picker, in the OS's own palette (aospal --pick) instead
//! of Hyprland's Qt one. xdg-desktop-portal-hyprland runs it for every app
//! that shares the screen (`custom_picker_binary` in xdph.conf): screens and
//! windows come in through its environment, the choice goes back on stdout as
//! `[SELECTION]<flags>/screen:NAME` or `/window:HANDLE`; nothing means cancel.

use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};

/// xdph's screens: `<name length>:<name>:x:y:w:h;` each (newer xdph), else
/// Hyprland's own list.
fn screens() -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(mut s) = std::env::var("XDPH_OUTPUT_SHARING_LIST") {
        while let Some((n, rest)) = s.split_once(':') {
            let Ok(n) = n.parse::<usize>() else { break };
            let (Some(name), Some(rest)) = (rest.get(..n), rest.get(n + 1..)) else {
                break;
            };
            let (geo, next) = rest.split_once(';').unwrap_or((rest, ""));
            let f: Vec<&str> = geo.split(':').collect();
            out.push((
                name.to_string(),
                f.get(2..4).map_or(String::new(), |s| s.join("×")),
            ));
            s = next.to_string();
        }
    }
    if out.is_empty()
        && let Ok(o) = Command::new("hyprctl").arg("monitors").output()
    {
        let text = String::from_utf8_lossy(&o.stdout);
        let mut lines = text.lines();
        while let Some(l) = lines.next() {
            if let Some(name) = l.strip_prefix("Monitor ").and_then(|r| r.split(' ').next()) {
                let mode = lines.next().unwrap_or("").trim();
                let size = mode.split('@').next().unwrap_or("").replace('x', "×");
                out.push((name.to_string(), size));
            }
        }
    }
    out
}

/// xdph's windows: `handle[HC>]class[HT>]title[HE>]address[HA>]` each.
fn windows() -> Vec<(String, String, String)> {
    let list = std::env::var("XDPH_WINDOW_SHARING_LIST").unwrap_or_default();
    list.split("[HA>]")
        .filter_map(|w| {
            let (h, r) = w.split_once("[HC>]")?;
            let (class, r) = r.split_once("[HT>]")?;
            let (title, _) = r.split_once("[HE>]")?;
            Some((h.to_string(), class.to_string(), title.to_string()))
        })
        .collect()
}

pub fn run(allow_token: bool) -> ExitCode {
    let clean = |s: &str| s.replace(['\t', '\n'], " ");
    let mut items = String::new();
    for (name, size) in screens() {
        items += &format!("screen:{n}\t{n}\t{size}\tScreen\n", n = clean(&name));
    }
    for (h, class, title) in windows() {
        let t = if title.is_empty() { &class } else { &title };
        items += &format!("window:{h}\t{}\t{}\tWindow\n", clean(t), clean(&class));
    }
    let Ok(mut p) = Command::new(crate::home().join(".local/bin/aospal"))
        .args(["--pick", "Share", "Nothing to share"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return ExitCode::FAILURE;
    };
    if let Some(mut i) = p.stdin.take() {
        let _ = i.write_all(items.as_bytes());
    }
    let mut id = String::new();
    if let Some(mut o) = p.stdout.take() {
        let _ = o.read_to_string(&mut id);
    }
    let _ = p.wait();
    let id = id.trim();
    if id.starts_with("screen:") || id.starts_with("window:") {
        println!("[SELECTION]{}/{id}", if allow_token { "r" } else { "" });
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_xdph_lists() {
        env();
        let s = super::screens();
        assert_eq!(s[0], ("DP-2".into(), "3440×1440".into()));
        assert_eq!(s[1].0, "HDMI:A");
        let w = super::windows();
        assert_eq!(w[0], ("12".into(), "kitty".into(), "~/src".into()));
    }

    #[allow(unsafe_code)]
    fn env() {
        // SAFETY: no other test reads or writes these variables.
        unsafe {
            std::env::set_var(
                "XDPH_OUTPUT_SHARING_LIST",
                "4:DP-2:0:0:3440:1440;6:HDMI:A:3440:0:1920:1080;",
            );
            std::env::set_var(
                "XDPH_WINDOW_SHARING_LIST",
                "12[HC>]kitty[HT>]~/src[HE>]94[HA>]",
            );
        }
    }
}
