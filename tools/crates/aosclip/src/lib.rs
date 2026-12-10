//! The clipboard history: one file per entry in `$XDG_STATE_HOME/aosclip`,
//! named by a hash of its bytes, newest by modification time. Storing a copy
//! that is already there only moves it to the top. Shared by the `aosclip`
//! command and aospad's clipboard tab.

use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::time::SystemTime;

/// Entries kept; the oldest go first.
pub const KEEP: usize = 100;
/// Copies larger than this are not kept.
pub const MAX: usize = 16 << 20;

pub struct Entry {
    /// 16 hex digits: the hash of its bytes.
    pub id: String,
    pub at: SystemTime,
    pub len: u64,
}

/// The history folder.
pub struct History(pub PathBuf);

impl Default for History {
    fn default() -> Self {
        let state = std::env::var_os("XDG_STATE_HOME").map_or_else(
            || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"),
            PathBuf::from,
        );
        History(state.join("aosclip"))
    }
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl History {
    /// Every entry, newest first.
    pub fn list(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().into_string().ok().filter(|n| valid(n))?;
                let m = e.metadata().ok()?;
                Some(Entry {
                    id,
                    at: m.modified().ok()?,
                    len: m.len(),
                })
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.at));
        v
    }

    fn path(&self, id: &str) -> io::Result<PathBuf> {
        if valid(id) {
            Ok(self.0.join(id))
        } else {
            Err(io::ErrorKind::InvalidInput.into())
        }
    }

    /// Keep `b` as the newest entry; its id. Empty, blank or oversized copies are skipped.
    pub fn add(&self, b: &[u8]) -> io::Result<Option<String>> {
        if b.len() > MAX || b.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        // FNV-1a: stable across builds, so a copy matches the entry it came from.
        let h = b.iter().fold(0xcbf29ce484222325u64, |h, &c| {
            (h ^ c as u64).wrapping_mul(0x100000001b3)
        });
        let id = format!("{h:016x}");
        // Private: what was copied is nobody else's business.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        let p = self.0.join(&id);
        match fs::File::options().write(true).open(&p) {
            Ok(f) => f.set_modified(SystemTime::now())?,
            Err(_) => {
                let tmp = self.0.join(format!(".{id}"));
                fs::write(&tmp, b)?;
                fs::rename(tmp, &p)?;
            }
        }
        for e in self.list().iter().skip(KEEP) {
            let _ = fs::remove_file(self.0.join(&e.id));
        }
        Ok(Some(id))
    }

    /// An entry's bytes.
    pub fn get(&self, id: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path(id)?)
    }

    /// An entry's first `n` bytes: enough for its preview.
    pub fn head(&self, id: &str, n: u64) -> io::Result<Vec<u8>> {
        let mut b = Vec::new();
        io::Read::take(fs::File::open(self.path(id)?)?, n).read_to_end(&mut b)?;
        Ok(b)
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.path(id)?)
    }

    pub fn clear(&self) {
        for e in self.list() {
            let _ = fs::remove_file(self.0.join(&e.id));
        }
    }
}

/// The MIME type to offer `b` as: an image's, or None for text.
pub fn mime(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ if std::str::from_utf8(&b[..b.len().min(4096)])
            .is_err_and(|e| e.error_len().is_some()) =>
        {
            Some("application/octet-stream")
        }
        _ => None,
    }
}

/// One line for a menu: the text on one line, or what an image or file is.
pub fn preview(b: &[u8], width: usize) -> String {
    match mime(b) {
        Some("image/png") if b.len() >= 24 => {
            let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
            format!("Image {}×{}", n(16), n(20))
        }
        Some(m) if m.starts_with("image/") => format!("Image ({})", &m[6..]),
        Some(_) => format!("Data, {} KB", b.len().div_ceil(1024)),
        None => {
            let t = String::from_utf8_lossy(&b[..b.len().min(width * 8)]);
            let mut s: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some((i, _)) = s.char_indices().nth(width) {
                s.truncate(i);
                s.push('…');
            }
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews() {
        assert_eq!(preview(b"  hello\n\tworld  ", 80), "hello world");
        assert_eq!(preview("añadir más texto".as_bytes(), 6), "añadir…");
        let mut png = vec![
            0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
        ];
        png.extend([0, 0, 7, 128, 0, 0, 4, 56]);
        assert_eq!(preview(&png, 80), "Image 1920×1080");
        assert_eq!(
            mime(&[0xff, 0xfe, 0x00, 0x80]),
            Some("application/octet-stream")
        );
        // Cut mid-character at the 4 KiB sniff is still text.
        let long = "é".repeat(3000);
        assert_eq!(mime(long.as_bytes()), None);
    }

    #[test]
    fn history() {
        let h = History(std::env::temp_dir().join(format!("aosclip-test-{}", std::process::id())));
        let tick = || std::thread::sleep(std::time::Duration::from_millis(20));
        let a = h.add(b"first").unwrap().unwrap();
        tick();
        let b = h.add(b"second").unwrap().unwrap();
        let ids = |h: &History| h.list().into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&h), [b.clone(), a.clone()]);
        tick();
        assert_eq!(h.add(b"first").unwrap().as_deref(), Some(a.as_str()));
        assert_eq!(ids(&h), [a.clone(), b.clone()]);
        assert_eq!(h.add(b" \n").unwrap(), None);
        assert_eq!(h.get(&a).unwrap(), b"first");
        h.delete(&b).unwrap();
        assert_eq!(h.list().len(), 1);
        assert!(h.get("../../etc/passwd").is_err());
        h.clear();
        assert!(h.list().is_empty());
        let _ = fs::remove_dir_all(&h.0);
    }
}
