//! Is the focused window fullscreen? Hyprland's event socket says when to
//! ask again; the request socket answers. Open only while there is an
//! activity to show.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub struct Hypr {
    dir: PathBuf,
    ev: UnixStream,
    buf: Vec<u8>,
}

impl AsFd for Hypr {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.ev.as_fd()
    }
}

impl Hypr {
    /// None when not under Hyprland.
    pub fn connect() -> Option<Hypr> {
        let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let run = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
        let dir = PathBuf::from(run).join("hypr").join(sig);
        let ev = UnixStream::connect(dir.join(".socket2.sock")).ok()?;
        ev.set_nonblocking(true).ok()?;
        Some(Hypr {
            dir,
            ev,
            buf: Vec::new(),
        })
    }

    /// Fullscreen proper (mode bit 2), not maximized.
    pub fn fullscreen(&self) -> bool {
        let ask = || -> std::io::Result<String> {
            let mut s = UnixStream::connect(self.dir.join(".socket.sock"))?;
            s.write_all(b"activewindow")?;
            let mut out = String::new();
            s.read_to_string(&mut out)?;
            Ok(out)
        };
        ask().is_ok_and(|o| is_full(&o))
    }

    /// Drain events. Some(true) when focus or fullscreen state may have
    /// changed, None when Hyprland hung up.
    pub fn read(&mut self) -> Option<bool> {
        let mut b = [0u8; 4096];
        loop {
            match self.ev.read(&mut b) {
                Ok(0) => return None,
                Ok(n) => self.buf.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        let end = self
            .buf
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |i| i + 1);
        let hit = self.buf[..end].split(|&c| c == b'\n').any(|l| {
            [
                &b"fullscreen>>"[..],
                b"activewindowv2>>",
                b"workspacev2>>",
                b"focusedmonv2>>",
                b"closewindow>>",
            ]
            .iter()
            .any(|p| l.starts_with(p))
        });
        self.buf.drain(..end);
        Some(hit)
    }
}

/// `fullscreen: N` of `hyprctl activewindow`: 1 maximized, 2 fullscreen, 3 both.
fn is_full(out: &str) -> bool {
    out.lines()
        .find_map(|l| l.trim().strip_prefix("fullscreen: "))
        .and_then(|v| v.trim().parse::<u8>().ok())
        .is_some_and(|v| v & 2 != 0)
}

#[test]
fn fullscreen_modes() {
    let w = |n| format!("Window 55 -> x:\n\tmapped: 1\n\tfullscreen: {n}\n\tfullscreenClient: 0\n");
    assert!(!is_full(&w(0)) && !is_full(&w(1)));
    assert!(is_full(&w(2)) && is_full(&w(3)));
    assert!(!is_full("Invalid"));
}
