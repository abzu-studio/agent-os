//! The voice tab: scope's state, the conversation and its settings, as the
//! parley module shows them. Reads the daemon's record in
//! `$XDG_RUNTIME_DIR/scope/` and its config (scope's own `conf.rs`),
//! checked four times a second while the tab is open.
//!
//! To the page: `{"state","log":[[kind,text]..],"voices":[..],
//! "voice":i or -1,"model","speak"}` when anything changes. From the
//! page, text: `voice <i>`, `model <name>`,
//! `speak <on|off>`, `talk` (start or stop listening, as a tap of Super+Space),
//! `ask <request>` (a typed request).

#[allow(dead_code)]
#[path = "../../scope/src/conf.rs"]
mod conf;

use std::io;
use std::time::{Duration, Instant, SystemTime};

use crate::js;
use conf::{Conf, MODELS, VOICES};

struct Voice {
    seen: Vec<Option<(SystemTime, u64)>>,
    at: Instant,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Voice {
        seen: Vec::new(),
        at: Instant::now(),
    }))
}

fn stamp() -> Vec<Option<(SystemTime, u64)>> {
    let d = conf::run_dir();
    [d.join("state"), d.join("log"), conf::file()]
        .iter()
        .map(|p| {
            std::fs::metadata(p)
                .and_then(|m| Ok((m.modified()?, m.len())))
                .ok()
        })
        .collect()
}

impl crate::Module for Voice {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.seen = stamp();
        let d = conf::run_dir();
        let st = std::fs::read_to_string(d.join("state")).unwrap_or_default();
        let log = std::fs::read_to_string(d.join("log")).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        let log: Vec<String> = lines[lines.len().saturating_sub(60)..]
            .iter()
            .filter_map(|l| l.split_once('\t'))
            .map(|(k, t)| {
                format!(
                    "[{},{}]",
                    js(k),
                    js(&t.chars().take(600).collect::<String>())
                )
            })
            .collect();
        let c = Conf::load();
        let voices: Vec<String> = VOICES.iter().map(|v| js(v.0)).collect();
        let voice = VOICES
            .iter()
            .position(|v| v.1 == c.voice)
            .map_or(-1, |i| i as i32);
        vec![
            format!(
                r#"{{"state":{},"log":[{}],"voices":[{}],"voice":{voice},"model":{},"speak":{}}}"#,
                js(&st),
                log.join(","),
                voices.join(","),
                js(&c.model),
                c.speak
            )
            .into_bytes(),
        ]
    }

    fn msg(&mut self, m: &[u8]) {
        let Some((k, v)) = std::str::from_utf8(m).ok().and_then(|m| m.split_once(' ')) else {
            return;
        };
        let mut c = Conf::load();
        match k {
            "voice" if let Some(p) = v.parse().ok().and_then(|i: usize| VOICES.get(i)) => {
                c.voice = p.1.into()
            }
            "model" if MODELS.contains(&v) => c.model = v.into(),
            "speak" => c.speak = v == "on",
            // Run by Hyprland, as Super+Space is, so the daemon gets the
            // desktop's environment and outlives deck. Down then up is a tap.
            // A typed request goes the same way, cut to what is safe inside quotes.
            "talk" | "ask" => {
                let bin = std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
                    .join(".local/bin/scope");
                let b = bin.display();
                let text: String = v
                    .chars()
                    .filter(|c| c.is_alphanumeric() || " .,?!:;%-".contains(*c))
                    .take(300)
                    .collect();
                let _ = crate::desktop::hypr(&if k == "ask" {
                    format!("dispatch hl.dsp.exec_cmd(\"{b} ask '{text}'\")")
                } else {
                    format!("dispatch hl.dsp.exec_cmd(\"{b} down && {b} up\")")
                });
                return;
            }
            _ => return,
        }
        if let Err(e) = c.save() {
            eprintln!("deck: voice settings: {e}");
        }
        self.at = Instant::now() - Duration::from_secs(1);
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.at.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.at = Instant::now();
        if stamp() != self.seen {
            out.extend(self.hello());
        }
    }
}
