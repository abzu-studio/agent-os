//! The palette tab: the command palette's items (`aospal --list`), run on
//! the desktop by id.
//!
//! To the page: a JSON array of aospal's items (`{"k","t","s","h","id"}`), when
//! the tab opens and again shortly after each run (windows come and go).
//! From the page: an item's id as UTF-8; Hyprland runs `aospal --run <id>`, so
//! it has the desktop session (a keybind is pressed on a Wayland keyboard).

use std::io;
use std::process::Command;
use std::time::{Duration, Instant};

struct Palette {
    /// When to send a fresh list, after a run.
    again: Option<Instant>,
    /// The list last sent: only its items run (their ids carry commands).
    list: Vec<u8>,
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
        list: Vec::new(),
    }))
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
        self.list.clone_from(&j);
        vec![j]
    }

    fn msg(&mut self, m: &[u8]) {
        let Ok(id) = std::str::from_utf8(m) else {
            return;
        };
        // An id runs a command line or Hyprland Lua, so only ids from the list
        // sent run; free text only as a question for your agent.
        let quoted = format!(
            "\"id\":\"{}\"",
            id.replace('\\', "\\\\").replace('"', "\\\"")
        );
        if !id.starts_with("c:")
            && !self
                .list
                .windows(quoted.len())
                .any(|w| w == quoted.as_bytes())
        {
            return;
        }
        let cmd = format!("{} --run '{}'", bin(), id.replace('\'', r"'\''"));
        // A Lua long string: nothing inside needs escaping.
        let mut eq = String::new();
        while cmd.contains(&format!("]{eq}]")) {
            eq.push('=');
        }
        let _ = crate::desktop::hypr(&format!("dispatch hl.dsp.exec_cmd([{eq}[{cmd}]{eq}])"));
        self.again = Some(Instant::now() + Duration::from_millis(600));
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.again.is_some_and(|t| t <= Instant::now()) {
            self.again = None;
            out.extend(self.hello());
        }
    }
}
