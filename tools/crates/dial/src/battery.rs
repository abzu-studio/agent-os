//! The system battery, straight from `/sys/class/power_supply` (no daemon).
//! None on a desktop: a mouse's or a phone's battery has scope `Device`.

use rustix::fd::{AsFd, OwnedFd};
use rustix::net::{self, AddressFamily, SocketFlags, SocketType, netlink};
use std::fs;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    /// Charge in percent, over every system battery.
    pub pct: u8,
    pub charging: bool,
    /// On mains power (charging, full or held at a charge limit).
    pub plugged: bool,
}

pub fn battery() -> Option<Battery> {
    let (mut now, mut full, mut caps, mut n) = (0, 0, 0, 0);
    let (mut charging, mut draining) = (false, false);
    for e in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let p = e.path();
        let r = |f: &str| fs::read_to_string(p.join(f)).unwrap_or_default();
        let num = |f: &str| r(f).trim().parse::<u64>().ok();
        if r("type").trim() != "Battery" || r("scope").trim() == "Device" {
            continue;
        }
        // Energy (µWh) or charge (µAh); two batteries weigh by their size.
        if let (Some(a), Some(b)) = (
            num("energy_now").or_else(|| num("charge_now")),
            num("energy_full").or_else(|| num("charge_full")),
        ) {
            (now, full) = (now + a, full + b);
        }
        caps += num("capacity").unwrap_or(0);
        n += 1;
        match r("status").trim() {
            "Charging" => charging = true,
            "Discharging" => draining = true,
            _ => {}
        }
    }
    (n > 0).then(|| Battery {
        pct: (now * 100).checked_div(full).unwrap_or(caps / n).min(100) as u8,
        charging,
        plugged: !draining,
    })
}

/// A socket that turns readable on kernel device events: a charger plugged in
/// or out, a battery's state changing. Check it with [`changed`].
pub fn watch() -> Option<OwnedFd> {
    let fd = net::socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        Some(netlink::KOBJECT_UEVENT),
    )
    .ok()?;
    net::bind(&fd, &netlink::SocketAddrNetlink::new(0, 1)).ok()?;
    Some(fd)
}

/// Drain the events [`watch`] queued; true if any was about power.
pub fn changed(fd: impl AsFd) -> bool {
    let (mut b, mut hit) = ([0u8; 4096], false);
    while let Ok((n, _)) = net::recv(&fd, &mut b, net::RecvFlags::empty()) {
        hit |= b[..n].windows(23).any(|w| w == b"SUBSYSTEM=power_supply\0");
    }
    hit
}
