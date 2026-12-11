//! The AirDrop tab (module `airdrop`): aosdrop's state, live, and its
//! controls from afar.
//!
//! Opening the tab connects to aosdrop's socket and watches (which starts
//! aosdrop, if it isn't running; it exits half a minute after the tab
//! closes, once the radio is given back). To the page: aosdrop's state JSON
//! as is, on every change. From the page, text: `on`, `off`, `accept <id>`,
//! `decline <id>`, `browse`, `open <path>`, `send <device>\t<path>` (only a
//! file aosdrop received: the companion app can't reach other desktop files).

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

struct Drop {
    s: BufReader<UnixStream>,
    last: Vec<u8>,
}

fn sock() -> io::Result<UnixStream> {
    UnixStream::connect(crate::runtime().join("aosdrop.sock"))
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let mut s = sock()?;
    writeln!(s, "watch")?;
    let mut d = Drop {
        s: BufReader::new(s),
        last: Vec::new(),
    };
    d.s.read_until(b'\n', &mut d.last)?;
    d.s.get_ref().set_nonblocking(true)?;
    Ok(Box::new(d))
}

impl crate::Module for Drop {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![self.last.clone()]
    }

    fn msg(&mut self, m: &[u8]) {
        let m = String::from_utf8_lossy(m);
        let (k, v) = m.split_once(' ').unwrap_or((&m, ""));
        let ok = match k {
            "on" | "off" | "browse" => v.is_empty(),
            "accept" | "decline" => v.parse::<u64>().is_ok(),
            // A path or a file to send must be one aosdrop has received.
            "open" | "send" => {
                let path = v.rsplit('\t').next().unwrap_or(v);
                !path.is_empty() && !v.contains('\n') && received(&self.last, path)
            }
            _ => false,
        };
        if ok {
            let _ = sock().and_then(|mut s| writeln!(s, "{m}"));
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let mut l = Vec::new();
        while let Ok(n) = self.s.read_until(b'\n', &mut l) {
            if n == 0 || !l.ends_with(b"\n") {
                break;
            }
            self.last = std::mem::take(&mut l);
            out.push(self.last.clone());
        }
    }
}

/// Whether the state lists `path` among the received files.
fn received(state: &[u8], path: &str) -> bool {
    let needle = format!("\"path\":{}", crate::js(path));
    String::from_utf8_lossy(state).contains(&needle)
}
