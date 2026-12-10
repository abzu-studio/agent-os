//! The clipboard tab: aosclip's history, and the desktop clipboard from afar.
//!
//! To the page: `{"items":[[id,kind,preview]..]}`, newest first, whenever the
//! history changes (checked four times a second while the tab is open). kind
//! is "text", "image" or "data". From the page, text: `copy <id>`,
//! `delete <id>`, `set <text>` (onto the desktop clipboard, and so into the
//! history), `shot` (the focused screen, as Shift+Print) and `clear`.
//! Copies run as aosclip commands through Hyprland, so they reach Wayland.

use std::io;
use std::time::{Duration, Instant, SystemTime};

use aosclip::{History, mime, preview};

use crate::js;

struct Clip {
    h: History,
    seen: Vec<(String, SystemTime)>,
    at: Instant,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Clip {
        h: History::default(),
        seen: Vec::new(),
        at: Instant::now(),
    }))
}

impl Clip {
    fn stamp(&self) -> Vec<(String, SystemTime)> {
        self.h.list().into_iter().map(|e| (e.id, e.at)).collect()
    }

    /// `aosclip <args>`, run by Hyprland.
    fn run(args: &str) {
        let home = std::env::var_os("HOME").unwrap_or_default();
        let bin = std::path::Path::new(&home).join(".local/bin/aosclip");
        let _ = crate::desktop::hypr(&format!(
            "dispatch hl.dsp.exec_cmd(\"{} {args}\")",
            bin.display()
        ));
    }
}

impl crate::Module for Clip {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.seen = self.stamp();
        let items: Vec<String> = self
            .seen
            .iter()
            .map(|(id, _)| {
                let b = self.h.head(id, 2048).unwrap_or_default();
                let kind = match mime(&b) {
                    None => "text",
                    Some(m) if m.starts_with("image/") => "image",
                    Some(_) => "data",
                };
                format!("[{},\"{kind}\",{}]", js(id), js(&preview(&b, 240)))
            })
            .collect();
        vec![format!(r#"{{"items":[{}]}}"#, items.join(",")).into_bytes()]
    }

    fn msg(&mut self, m: &[u8]) {
        let m = String::from_utf8_lossy(m);
        let (k, v) = m.split_once(' ').unwrap_or((&m, ""));
        // Ids are 16 hex digits (History checks), so they are safe in the command line.
        let id = (v.len() == 16 && v.bytes().all(|b| b.is_ascii_hexdigit())).then_some(v);
        match (k, id) {
            ("copy", Some(id)) => Clip::run(&format!("copy {id}")),
            ("delete", Some(id)) => drop(self.h.delete(id)),
            ("set", _) => {
                if let Ok(Some(id)) = self.h.add(v.as_bytes()) {
                    Clip::run(&format!("copy {id}"));
                }
            }
            ("shot", _) => Clip::run("shot screen"),
            ("clear", _) => Clip::run("clear"),
            _ => return,
        }
        self.at = Instant::now() - Duration::from_secs(1);
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.at.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.at = Instant::now();
        if self.stamp() != self.seen {
            out.extend(self.hello());
        }
    }
}
