//! Brightness in percent. A laptop panel's backlight goes through logind
//! (any user at the seat may set it); an external monitor's goes over DDC/CI,
//! the VESA control channel on its cable (`/dev/i2c-*`, which
//! `60-ddc.rules` opens to the user at the seat). The value last set, and
//! where each monitor answers, are kept in `$XDG_RUNTIME_DIR`, so a front end
//! asks the monitor once per login and never waits on it again.

// One ioctl: which address on the bus to talk to.
#![allow(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

const I2C_SLAVE: rustix::ioctl::Opcode = 0x0703;
/// DDC/CI's address on the bus, and the EDID's.
const DDC: usize = 0x37;
const EDID: usize = 0x50;
/// The VCP code for luminance.
const LUMA: u8 = 0x10;
/// What a monitor needs between two messages (DDC/CI 1.1: 40 to 50 ms).
const GAP: Duration = Duration::from_millis(50);

/// Where a monitor's brightness is set.
#[derive(Clone, PartialEq, Debug)]
enum Dev {
    /// A backlight in /sys/class/backlight.
    Panel(String),
    /// An I²C bus in /dev.
    Bus(String),
    /// Nothing answers: remembered, so it isn't searched for again.
    None,
}

/// One cached monitor: percent, the device's maximum, and the device.
#[derive(Clone)]
struct Entry {
    name: String,
    pct: u8,
    max: u16,
    dev: Dev,
}

fn cache() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()))
        .join("aos-brightness")
}

fn load() -> Vec<Entry> {
    fs::read_to_string(cache())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            let (name, pct, max, dev) = (w.next()?, w.next()?, w.next()?, w.next()?);
            Some(Entry {
                name: name.into(),
                pct: pct.parse().ok()?,
                max: max.parse().ok()?,
                dev: match dev.split_once(':')? {
                    ("panel", d) => Dev::Panel(d.into()),
                    ("bus", d) => Dev::Bus(d.into()),
                    _ => Dev::None,
                },
            })
        })
        .collect()
}

fn store(e: Entry) {
    let mut all = load();
    all.retain(|x| x.name != e.name);
    all.push(e);
    let s: String = all
        .iter()
        .map(|e| {
            let dev = match &e.dev {
                Dev::Panel(d) => format!("panel:{d}"),
                Dev::Bus(d) => format!("bus:{d}"),
                Dev::None => "none:".into(),
            };
            format!("{} {} {} {dev}\n", e.name, e.pct, e.max)
        })
        .collect();
    let _ = fs::write(cache(), s);
}

/// Open a bus and point it at `addr`.
fn bus(dev: &str, addr: usize) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(Path::new("/dev").join(dev))?;
    // SAFETY: I2C_SLAVE takes the 7-bit address as an integer.
    unsafe {
        rustix::ioctl::ioctl(
            &f,
            rustix::ioctl::IntegerSetter::<I2C_SLAVE>::new_usize(addr),
        )
    }?;
    Ok(f)
}

/// A DDC/CI message: the host's source address, the length, the body, a checksum.
fn msg(body: &[u8]) -> Vec<u8> {
    let mut m = vec![0x51, 0x80 | body.len() as u8];
    m.extend_from_slice(body);
    m.push(m.iter().fold(0x6e, |a, b| a ^ b));
    m
}

/// The monitor's luminance and its maximum.
fn ddc_get(dev: &str) -> io::Result<(u16, u16)> {
    let mut f = bus(dev, DDC)?;
    for _ in 0..3 {
        f.write_all(&msg(&[0x01, LUMA]))?;
        sleep(GAP);
        let mut r = [0u8; 11];
        // A reply: source, length, 0x02, result, code, type, max, current.
        if f.read_exact(&mut r).is_ok() && r[2] == 0x02 && r[3] == 0 && r[4] == LUMA {
            let w = |i: usize| u16::from(r[i]) << 8 | u16::from(r[i + 1]);
            return Ok((w(8), w(6).max(1)));
        }
        sleep(GAP);
    }
    Err(io::Error::other("the monitor did not answer"))
}

fn ddc_set(dev: &str, v: u16) -> io::Result<()> {
    let [hi, lo] = v.to_be_bytes();
    bus(dev, DDC)?.write_all(&msg(&[0x03, LUMA, hi, lo]))
}

fn edid(dev: &str) -> Option<[u8; 128]> {
    let mut f = bus(dev, EDID).ok()?;
    f.write_all(&[0]).ok()?;
    let mut e = [0u8; 128];
    f.read_exact(&mut e).ok()?;
    (e[..8] == [0, 255, 255, 255, 255, 255, 255, 0]).then_some(e)
}

/// Where Hyprland's output `name` (as `DP-2`) is set.
fn find(name: &str) -> Option<Dev> {
    if ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p)) {
        let b = fs::read_dir("/sys/class/backlight")
            .ok()?
            .flatten()
            .next()?;
        return Some(Dev::Panel(b.file_name().to_string_lossy().into()));
    }
    let conn = fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|f| f.to_str())
                .and_then(|f| f.split_once('-'))
                .is_some_and(|(card, n)| card.starts_with("card") && n == name)
        })?;
    // Most drivers link the connector to its bus.
    if let Ok(p) = fs::read_link(conn.join("ddc"))
        && let Some(b) = p.file_name()
    {
        return Some(Dev::Bus(b.to_string_lossy().into()));
    }
    // Others (NVIDIA's) don't: the bus whose EDID is this connector's, or
    // the only one that has an EDID at all.
    let want = fs::read(conn.join("edid")).unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    for e in fs::read_dir("/dev").ok()?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !n.starts_with("i2c-") {
            continue;
        }
        if let Some(x) = edid(&n) {
            if want.len() >= 128 && want[..128] == x {
                return Some(Dev::Bus(n));
            }
            found.push(n);
        }
    }
    (found.len() == 1 && want.len() < 128).then(|| Dev::Bus(found.remove(0)))
}

fn sys(panel: &str, f: &str) -> Option<u16> {
    fs::read_to_string(Path::new("/sys/class/backlight").join(panel).join(f))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn read(dev: &Dev) -> io::Result<(u16, u16)> {
    match dev {
        Dev::Panel(p) => match (sys(p, "brightness"), sys(p, "max_brightness")) {
            (Some(v), Some(m)) => Ok((v, m.max(1))),
            _ => Err(io::ErrorKind::NotFound.into()),
        },
        Dev::Bus(b) => ddc_get(b),
        Dev::None => Err(io::ErrorKind::NotFound.into()),
    }
}

fn write(dev: &Dev, v: u16) -> io::Result<()> {
    match dev {
        Dev::Panel(p) => {
            let ok = Command::new("busctl")
                .args([
                    "call",
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1/session/auto",
                    "org.freedesktop.login1.Session",
                    "SetBrightness",
                    "ssu",
                    "backlight",
                    p,
                    &v.to_string(),
                ])
                .status()?
                .success();
            ok.then_some(())
                .ok_or_else(|| io::Error::other("logind refused"))
        }
        Dev::Bus(b) => ddc_set(b, v),
        Dev::None => Err(io::ErrorKind::NotFound.into()),
    }
}

fn entry(name: &str) -> Option<Entry> {
    let e = match load().into_iter().find(|e| e.name == name) {
        Some(e) => e,
        None => {
            let dev = find(name).unwrap_or(Dev::None);
            let (v, max) = read(&dev).unwrap_or((0, 0));
            let e = Entry {
                name: name.into(),
                pct: (u32::from(v) * 100 / u32::from(max.max(1))).min(100) as u8,
                max,
                dev: if max > 0 { dev } else { Dev::None },
            };
            store(e.clone());
            e
        }
    };
    (e.dev != Dev::None).then_some(e)
}

/// Look again for monitors that didn't answer (DDC/CI may have been turned
/// on in the monitor's menu since).
pub fn retry() {
    let all = load();
    if all.iter().any(|e| e.dev == Dev::None) {
        let _ = fs::remove_file(cache());
        all.into_iter()
            .filter(|e| e.dev != Dev::None)
            .for_each(store);
    }
}

/// Monitor `name`'s brightness, if it can be set.
pub fn get(name: &str) -> Option<u8> {
    entry(name).map(|e| e.pct)
}

/// Set monitor `name`'s brightness to `pct` percent.
pub fn set(name: &str, pct: u8) -> io::Result<()> {
    let e = entry(name).ok_or_else(|| io::Error::other("this screen's brightness can't be set"))?;
    let pct = pct.min(100);
    write(
        &e.dev,
        (u32::from(pct) * u32::from(e.max)).div_ceil(100) as u16,
    )?;
    store(Entry { pct, ..e });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn message() {
        // ddcutil's "setvcp 10 50": 51 84 03 10 00 32 and its checksum.
        assert_eq!(
            super::msg(&[0x03, 0x10, 0x00, 0x32]),
            [
                0x51,
                0x84,
                0x03,
                0x10,
                0x00,
                0x32,
                0x6e ^ 0x51 ^ 0x84 ^ 0x03 ^ 0x10 ^ 0x32
            ]
        );
    }
}
