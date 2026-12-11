//! The palette tab: the command palette's items (`aospal --list`), previewed
//! and run on the desktop by id, and its calculator.
//!
//! To the page: a JSON array of aospal's items (`{"k","t","s","h","id"}`), when
//! the tab opens and again shortly after each run (windows come and go);
//! `{"id":..,"detail":..}` an item's preview (`aospal --detail`);
//! `{"q":..,"calc":..}` a sum or conversion (null when the text is none).
//! From the page: an item's id as UTF-8 to run it; `?<id>` for its preview;
//! `#<text>` to work it out. Hyprland runs `aospal --run <id>`, so it has the
//! desktop session (a keybind is pressed on a Wayland keyboard).

#[path = "../../aospal/src/calc.rs"]
mod calc;

use std::io;
use std::process::Command;
use std::time::{Duration, Instant};

struct Palette {
    /// When to send a fresh list, after a run.
    again: Option<Instant>,
    /// The list and previews sent: only ids in them run (they carry commands).
    sent: Vec<u8>,
    /// Answers waiting for the next tick.
    out: Vec<Vec<u8>>,
}

fn bin() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let b = format!("{home}/.local/bin/aospal");
    if std::path::Path::new(&b).exists() {
        b
    } else {
        "aospal".into()
    }
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Palette {
        again: None,
        sent: Vec::new(),
        out: Vec::new(),
    }))
}

impl Palette {
    /// Whether `id` came from the desktop (a list or a preview sent).
    fn known(&self, id: &str) -> bool {
        let q = crate::js(id);
        self.sent.windows(q.len()).any(|w| w == q.as_bytes())
    }
}

impl crate::Module for Palette {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        let out = Command::new(bin()).arg("--list").output();
        let lines = out.map(|o| o.stdout).unwrap_or_default();
        let items: Vec<&[u8]> = lines
            .split(|&c| c == b'\n')
            .filter(|l| !l.is_empty())
            .collect();
        let mut j = b"[".to_vec();
        j.extend(items.join(&b','));
        j.push(b']');
        self.sent.clone_from(&j);
        vec![j]
    }

    fn msg(&mut self, m: &[u8]) {
        let Ok(m) = std::str::from_utf8(m) else {
            return;
        };
        if let Some(q) = m.strip_prefix('#') {
            let c = calc::eval(q).map_or("null".into(), |c| {
                let t: Vec<String> = c
                    .table
                    .iter()
                    .map(|(x, u)| format!("[{},{}]", crate::js(u), crate::js(x)))
                    .collect();
                format!(
                    r#"{{"value":{},"expr":{},"table":[{}]}}"#,
                    crate::js(&c.value),
                    crate::js(&c.expr),
                    t.join(",")
                )
            });
            self.out
                .push(format!(r#"{{"q":{},"calc":{c}}}"#, crate::js(q)).into_bytes());
            return;
        }
        if let Some(id) = m.strip_prefix('?') {
            if !self.known(id) {
                return;
            }
            let d = Command::new(bin()).args(["--detail", id]).output();
            let d = d.map(|o| o.stdout).unwrap_or_default();
            let d = String::from_utf8_lossy(&d);
            if d.trim().is_empty() {
                return;
            }
            let j = format!(r#"{{"id":{},"detail":{}}}"#, crate::js(id), d.trim());
            self.sent.extend_from_slice(j.as_bytes());
            self.out.push(j.into_bytes());
            return;
        }
        // An id runs a command line or Hyprland Lua, so only ids the desktop
        // sent run; free text only as a question for your agent or a copy.
        let free = m.starts_with("c:") || m.starts_with("C:") || m.starts_with("=:");
        if !free && !self.known(m) {
            return;
        }
        let cmd = format!("{} --run '{}'", bin(), m.replace('\'', r"'\''"));
        // A Lua long string: nothing inside needs escaping.
        let mut eq = String::new();
        while cmd.contains(&format!("]{eq}]")) {
            eq.push('=');
        }
        let _ = crate::desktop::hypr(&format!("dispatch hl.dsp.exec_cmd([{eq}[{cmd}]{eq}])"));
        self.again = Some(Instant::now() + Duration::from_millis(600));
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        out.append(&mut self.out);
        if self.again.is_some_and(|t| t <= Instant::now()) {
            self.again = None;
            out.extend(self.hello());
        }
    }
}
