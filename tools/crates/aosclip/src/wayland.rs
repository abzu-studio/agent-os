//! The Wayland desktop's side: the clipboard through wl-clipboard, captures
//! through slurp and grim, text through tesseract, menus through wofi.

use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use aosclip::{History, mime, preview};

use crate::line;

pub fn watch() -> io::Result<()> {
    Err(Command::new("wl-paste")
        .arg("--watch")
        .arg(std::env::current_exe()?)
        .arg("store")
        .exec())
}

/// Run a command to its end: its stdout, or an error naming it.
pub fn run(c: &mut Command) -> io::Result<Vec<u8>> {
    let o = c.stderr(Stdio::inherit()).output()?;
    if o.status.success() {
        Ok(o.stdout)
    } else {
        Err(io::Error::other(format!(
            "{} failed",
            c.get_program().to_string_lossy()
        )))
    }
}

/// Run a command with `input` on its stdin: its stdout, or None if it failed (or was dismissed).
fn feed(c: &mut Command, input: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let mut p = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    p.stdin.take().map(|mut i| i.write_all(input));
    let o = p.wait_with_output()?;
    Ok(o.status.success().then_some(o.stdout))
}

pub fn copy(b: &[u8]) -> io::Result<()> {
    let mut c = Command::new("wl-copy");
    if let Some(m) = mime(b) {
        c.args(["--type", m]);
    }
    feed(c.stdout(Stdio::null()), b).map(drop)
}

fn notify(title: &str, body: &str, icon: Option<&Path>) {
    let mut c = Command::new("notify-send");
    c.args(["-a", "Agent OS", "-t", "4000"]);
    if let Some(i) = icon {
        c.arg("-i").arg(i);
    }
    let _ = c.args([title, body]).status();
}

/// A wofi menu: the chosen (or typed) line, or None when dismissed.
fn wofi(prompt: &str, lines: &str) -> io::Result<Option<String>> {
    let o = feed(
        Command::new("wofi").args([
            "--dmenu",
            "--insensitive",
            "--cache-file",
            "/dev/null",
            "--prompt",
            prompt,
        ]),
        lines.as_bytes(),
    )?;
    Ok(o.map(|o| {
        String::from_utf8_lossy(&o)
            .trim_end_matches('\n')
            .to_owned()
    }))
}

pub fn pick(h: &History) -> io::Result<()> {
    let es = h.list();
    let lines: Vec<String> = es.iter().map(|e| line(h, &e.id)).collect();
    if let Some(c) = wofi("Clipboard", &lines.join("\n"))?
        && let Some(i) = lines.iter().position(|l| *l == c)
    {
        copy(&h.get(&es[i].id)?)?;
    }
    Ok(())
}

/// A region picked with the mouse ("x,y wxh"), or None when dismissed.
/// No outline: the screen dims and the region stays clear.
fn region() -> io::Result<Option<String>> {
    let o = Command::new("slurp")
        .args(["-b", "0b0d1a80", "-s", "00000000", "-w", "0"])
        .stderr(Stdio::null())
        .output()?;
    let g = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    Ok((o.status.success() && !g.is_empty()).then_some(g))
}

/// `$XDG_PICTURES_DIR/Screenshots`.
fn folder() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let pics = std::fs::read_to_string(home.join(".config/user-dirs.dirs"))
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("XDG_PICTURES_DIR=\""))
                .map(|p| {
                    p.trim_end_matches('"')
                        .replace("$HOME", &home.to_string_lossy())
                })
        })
        .map_or_else(|| home.join("Pictures"), PathBuf::from);
    pics.join("Screenshots")
}

/// Capture a region (or the focused screen), save it and copy it: its path.
pub fn shot(screen: bool) -> io::Result<Option<PathBuf>> {
    let mut grim = Command::new("grim");
    if screen {
        // The focused monitor, from Hyprland: `"monitor": "DP-1",`.
        let j = run(Command::new("hyprctl").args(["-j", "activeworkspace"]))?;
        let j = String::from_utf8_lossy(&j);
        let m = j
            .split_once("\"monitor\":")
            .and_then(|(_, r)| r.split('"').nth(1))
            .ok_or_else(|| io::Error::other("no focused monitor"))?;
        grim.args(["-o", m]);
    } else {
        let Some(g) = region()? else { return Ok(None) };
        grim.args(["-g", &g]);
    }
    let png = run(grim.arg("-"))?;
    let at = run(Command::new("date").arg("+%Y-%m-%d_%H-%M-%S"))?;
    let dir = folder();
    std::fs::create_dir_all(&dir)?;
    let p = dir.join(format!(
        "Screenshot_{}.png",
        String::from_utf8_lossy(&at).trim()
    ));
    std::fs::write(&p, &png)?;
    copy(&png)?;
    notify("Screenshot copied", &p.to_string_lossy(), Some(&p));
    Ok(Some(p))
}

/// Text in a region: tesseract, in every language it has installed.
pub fn ocr() -> io::Result<()> {
    let Some(g) = region()? else { return Ok(()) };
    // Twice the pixels: tesseract reads screen-sized type far better.
    let png = run(Command::new("grim").args(["-s", "2", "-g", &g, "-"]))?;
    let langs = run(Command::new("tesseract").arg("--list-langs"))?;
    let langs: Vec<&str> = std::str::from_utf8(&langs)
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter(|l| *l != "osd")
        .collect();
    let mut t = Command::new("tesseract");
    t.args(["stdin", "stdout"]).stderr(Stdio::null());
    if !langs.is_empty() {
        t.args(["-l", &langs.join("+")]);
    }
    let text = feed(&mut t, &png)?.unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let text = text.trim();
    if text.is_empty() {
        notify("No text found", "Try a larger region", None);
    } else {
        copy(text.as_bytes())?;
        notify("Text copied", &preview(text.as_bytes(), 120), None);
    }
    Ok(())
}

/// A region, then a question, then your agent in a terminal with both, in
/// the screenshots folder so it may read the capture.
pub fn ask() -> io::Result<()> {
    let Some(a) = aosagent::active().filter(|a| a.installed()) else {
        notify(
            "No AI agent installed",
            "Turn one on in Settings > Modules",
            None,
        );
        return Ok(());
    };
    let Some(p) = shot(false)? else { return Ok(()) };
    let Some(q) = wofi(&format!("Ask {} about it", a.label), "")? else {
        return Ok(());
    };
    let q = if q.trim().is_empty() {
        "What's in this screenshot?"
    } else {
        q.trim()
    };
    Command::new("aosagent")
        .args(["ask", "--dir"])
        .arg(folder())
        .arg(format!("{q}\n\n{}", p.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}
