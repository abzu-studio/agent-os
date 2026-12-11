//! The activity tab: aoslive's notification center and AI agent sessions, over
//! its `org.agentos.Live` D-Bus interface (aoslive is the session's
//! notification server).
//!
//! To the page: aoslive's `List()` JSON, `{"notes":[..],"agents":[..]}`, on
//! open and on every `Changed` signal; `{"off":true}` while aoslive is not
//! running. From the page, text: `dismiss <id>` (0: all), `invoke <id> <action>`,
//! `allow <id>`, `deny <id>`, `cards 0|1` (show the desktop's live cards; aoslive
//! sees the switch file change and sends `Changed`).

use std::io;

use aosblue::dbus::{Arg, Bus, ERROR, RETURN, SIGNAL};

const LIVE: &str = "org.agentos.Live";
const PATH: &str = "/org/agentos/Live";

struct Activity {
    bus: Bus,
    /// The List() call waiting for its reply.
    asked: Option<u32>,
    last: Vec<u8>,
    out: Option<Vec<u8>>,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let mut bus = Bus::session()?;
    bus.watch(&format!(
        "type='signal',interface='{LIVE}',member='Changed'"
    ))?;
    // aoslive starting or stopping: ask again.
    bus.watch(&format!(
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{LIVE}'"
    ))?;
    let mut a = Activity {
        bus,
        asked: None,
        last: br#"{"off":true}"#.to_vec(),
        out: None,
    };
    a.list();
    Ok(Box::new(a))
}

impl Activity {
    fn list(&mut self) {
        self.asked = self.bus.call(LIVE, PATH, LIVE, "List", &[]).ok();
    }
}

impl crate::Module for Activity {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![self.last.clone()]
    }

    fn msg(&mut self, m: &[u8]) {
        let m = std::str::from_utf8(m).unwrap_or_default();
        let mut w = m.splitn(3, ' ');
        let (k, id) = (w.next().unwrap_or_default(), w.next().unwrap_or_default());
        let n = id.parse().unwrap_or(0);
        if k == "cards" {
            let _ = aosset::session::set_cards(n == 1);
            return;
        }
        let id = Arg::U32(n);
        let _ = match k {
            "dismiss" => self.bus.call(LIVE, PATH, LIVE, "Dismiss", &[id]),
            "invoke" => {
                let action = w.next().unwrap_or("default");
                self.bus
                    .call(LIVE, PATH, LIVE, "Invoke", &[id, Arg::Str(action)])
            }
            "allow" | "deny" => {
                self.bus
                    .call(LIVE, PATH, LIVE, "Answer", &[id, Arg::Bool(k == "allow")])
            }
            _ => return,
        };
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        for m in self.bus.read().unwrap_or_default() {
            match m.kind {
                SIGNAL => self.list(),
                RETURN | ERROR if Some(m.reply) == self.asked => {
                    self.asked = None;
                    let s = match m.arg(0).str() {
                        Some(s) if m.kind == RETURN => s.as_bytes().to_vec(),
                        _ => br#"{"off":true}"#.to_vec(),
                    };
                    if s != self.last {
                        self.last = s;
                        self.out = Some(self.last.clone());
                    }
                }
                _ => {}
            }
        }
        out.extend(self.out.take());
    }
}
