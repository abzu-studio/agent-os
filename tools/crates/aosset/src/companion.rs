//! Devices paired with the companion app (`aospad`). A device pairs by typing
//! a code the desktop shows; it then holds a random key in a cookie. Here, one
//! line per device in `~/.local/state/aospad/devices` (mode 0600):
//! `<SHA-1 of its key, hex> <paired, epoch seconds> <name>`. Only the hash is
//! kept, so the file never holds a working key. Forgetting a device drops its
//! line, and aospad closes its connections at once.

use std::fs;
use std::io::{self, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const PORT: u16 = 7700;

pub struct Device {
    pub hash: String,
    pub when: u64,
    pub name: String,
}

pub fn path() -> PathBuf {
    crate::home().join(".local/state/aospad/devices")
}

pub fn list() -> Vec<Device> {
    fs::read_to_string(path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut w = l.splitn(3, ' ');
            Some(Device {
                hash: w
                    .next()
                    .filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))?
                    .to_owned(),
                when: w.next()?.parse().ok()?,
                name: w.next().unwrap_or("Device").to_owned(),
            })
        })
        .collect()
}

fn save(all: &[Device]) -> io::Result<()> {
    let p = path();
    fs::create_dir_all(p.parent().unwrap_or(&p))?;
    let tmp = p.with_extension("new");
    let body: String = all
        .iter()
        .map(|d| format!("{} {} {}\n", d.hash, d.when, d.name))
        .collect();
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?
        .write_all(body.as_bytes())?;
    fs::rename(tmp, p)
}

/// Pair a device: its key's hash, and a name from the device itself
/// (letters, digits and spaces only, so a line stays a line).
pub fn add(hash: &str, name: &str) -> io::Result<()> {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(32)
        .collect();
    let mut all = list();
    all.push(Device {
        hash: hash.to_owned(),
        when: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        name: match name.trim() {
            "" => "Device".into(),
            n => n.into(),
        },
    });
    save(&all)
}

impl Device {
    /// A short id that stays with the device while the list changes under a
    /// front end: the hash's first 64 bits.
    pub fn id(&self) -> u64 {
        u64::from_str_radix(&self.hash[..16], 16).unwrap_or(0)
    }
}

pub fn forget(id: u64) -> io::Result<()> {
    let mut all = list();
    let n = all.len();
    all.retain(|d| d.id() != id);
    if all.len() < n { save(&all) } else { Ok(()) }
}

/// The address to open on a device (a UDP connect sends nothing).
pub fn address() -> String {
    let ip = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and(s.local_addr()))
        .map_or(IpAddr::from([127, 0, 0, 1]), |a| a.ip());
    format!("http://{ip}:{PORT}/")
}
