//! `aosclip`: clipboard history and screenshots for Agent OS.
//!
//! No daemon of its own: `aosclip watch` becomes `wl-paste --watch`, which
//! sleeps on the Wayland socket and runs `aosclip store` once per copy.
//! Everything else is a short command bound to a key: a menu of the history
//! (wofi), a region or screen capture (slurp, grim), text from a region
//! (tesseract), or a region handed to your AI agent in a terminal.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use aosclip::{History, mime, preview};

const USAGE: &str = "usage: aosclip <command>
  watch          keep every copy in the history (run once at login)
  pick           choose from the history in a menu and copy it
  list           the history, newest first: <id><TAB><preview> per line
  copy <id>      copy a history entry again
  delete <id>    forget one entry
  clear          forget the whole history and empty the clipboard
  shot           capture a region: saved to Pictures/Screenshots and copied
  shot screen    capture the focused screen
  ocr            copy the text in a region
  ask            capture a region and ask your AI agent about it
  store          keep the copy on stdin (what watch runs)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let h = History::default();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["watch"] => watch(),
        ["store"] => store(&h),
        ["pick"] => pick(&h),
        ["list"] => {
            let mut o = io::stdout().lock();
            h.list()
                .iter()
                .try_for_each(|e| writeln!(o, "{}\t{}", e.id, line(&h, &e.id)))
        }
        ["copy", id] => h.get(id).and_then(|b| copy(&b)),
        ["delete", id] => h.delete(id),
        ["clear"] => {
            h.clear();
            run(Command::new("wl-copy").arg("--clear")).map(drop)
        }
        ["shot"] => shot(false).map(drop),
        ["shot", "screen"] => shot(true).map(drop),
        ["ocr"] => ocr(),
        ["ask"] => ask(),
        _ => {
            println!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("aosclip: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn line(h: &History, id: &str) -> String {
    preview(&h.head(id, 1024).unwrap_or_default(), 90)
}

fn watch() -> io::Result<()> {
    Err(Command::new("wl-paste")
        .arg("--watch")
        .arg(std::env::current_exe()?)
        .arg("store")
        .exec())
}

fn store(h: &History) -> io::Result<()> {
    let mut b = Vec::new();
    io::stdin()
        .take(aosclip::MAX as u64 + 1)
        .read_to_end(&mut b)?;
    // wl-paste marks copies from password managers "sensitive": never kept.
    if std::env::var("CLIPBOARD_STATE").is_ok_and(|s| s == "data") {
        h.add(&b)?;
    }
    Ok(())
}

/// Run a command to its end: its stdout, or an error naming it.
fn run(c: &mut Command) -> io::Result<Vec<u8>> {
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

fn copy(b: &[u8]) -> io::Result<()> {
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

fn pick(h: &History) -> io::Result<()> {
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
fn shot(screen: bool) -> io::Result<Option<PathBuf>> {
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
fn ocr() -> io::Result<()> {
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
fn ask() -> io::Result<()> {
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
