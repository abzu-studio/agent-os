//! Tabs whose desktop program speaks lines on its Unix socket: music
//! (aosmusic), cast (aoscast) and mail (aosmail).
//!
//! Lines both ways. The page's commands go through as they are (`next`,
//! `search daft punk`, `record`); the program's JSON lines (`{"state":..}`,
//! `{"list":..}`) come back as frames. Opening the tab starts the program by
//! socket activation; it does nothing heavy until the first command.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

struct Line {
    sock: &'static str,
    s: UnixStream,
    buf: Vec<u8>,
    /// The last state and the last list of each kind, for clients that join.
    last: Vec<Vec<u8>>,
}

pub fn open(sock: &'static str) -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Line {
        sock,
        s: watch(sock)?,
        buf: Vec::new(),
        last: Vec::new(),
    }))
}

/// A watcher's connection to the program (socket activation starts it).
fn watch(sock: &str) -> io::Result<UnixStream> {
    let mut s = UnixStream::connect(crate::runtime().join(sock))?;
    s.write_all(b"watch\n")?;
    s.set_nonblocking(true)?;
    Ok(s)
}

/// What a line replaces in `last`: `{"state"`, or `{"list":"search"` per list.
/// Errors aren't kept.
fn kind(l: &[u8]) -> Option<&[u8]> {
    if l.starts_with(b"{\"state\"") {
        Some(&l[..8])
    } else if l.starts_with(b"{\"list\"") {
        l.iter().position(|&c| c == b',').map(|n| &l[..n])
    } else {
        None
    }
}

impl crate::Module for Line {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.last.clone()
    }

    fn msg(&mut self, m: &[u8]) {
        if !m.is_empty() && !m.contains(&b'\n') {
            let _ = self.s.write_all(&[m, b"\n"].concat());
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let mut b = [0; 65536];
        loop {
            match self.s.read(&mut b) {
                Ok(n @ 1..) => self.buf.extend_from_slice(&b[..n]),
                // It restarted (an update, or it quit idle): watch the new one.
                Ok(0) => match watch(self.sock) {
                    Ok(s) => (self.s, self.buf) = (s, Vec::new()),
                    Err(_) => break,
                },
                Err(_) => break,
            }
        }
        while let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
            let mut l: Vec<u8> = self.buf.drain(..=i).collect();
            l.pop();
            if let Some(k) = kind(&l).map(<[u8]>::to_vec) {
                self.last.retain(|o| kind(o) != Some(&k));
                self.last.push(l.clone());
            }
            out.push(l);
        }
    }
}
