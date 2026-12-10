//! The music tab: aosmusic (YouTube Music) over its Unix socket.
//!
//! Lines both ways. The page's commands go through as they are (`next`,
//! `search daft punk`, `play <id> LM`); aosmusic's JSON lines (`{"state":..}`,
//! `{"list":..}`) come back as frames. Opening the tab starts aosmusic by
//! socket activation, but not the player: that waits for the first command.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

struct Music {
    s: UnixStream,
    buf: Vec<u8>,
    /// The last state and the last list of each kind, for clients that join.
    last: Vec<Vec<u8>>,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Music {
        s: watch()?,
        buf: Vec::new(),
        last: Vec::new(),
    }))
}

/// A watcher's connection to aosmusic (socket activation starts it).
fn watch() -> io::Result<UnixStream> {
    let mut s = UnixStream::connect(crate::runtime().join("aosmusic.sock"))?;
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

impl crate::Module for Music {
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
                // aosmusic restarted (an update, or it quit): watch the new one.
                Ok(0) => match watch() {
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
