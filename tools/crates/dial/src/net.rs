//! Networks, through NetworkManager's own CLI (`nmcli`, already on every
//! install): Wi-Fi on or off, nearby networks, the wired link.

use std::process::{Child, Command, Stdio};

use crate::Jobs;

#[derive(Clone, PartialEq)]
pub struct Net {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub active: bool,
    /// NetworkManager has a saved connection for it.
    pub known: bool,
}

#[derive(Default, Clone, PartialEq)]
pub struct State {
    /// Wi-Fi on or off; None without NetworkManager.
    pub wifi: Option<bool>,
    /// The wired connection in use.
    pub wired: Option<String>,
    /// Strongest first, the one in use on top.
    pub nets: Vec<Net>,
}

/// nmcli's terse output for `args`, as lines of fields (`\:` is a colon).
fn terse(args: &[&str]) -> Option<Vec<Vec<String>>> {
    let o = Command::new("nmcli").arg("-t").args(args).output().ok()?;
    o.status.success().then_some(())?;
    let lines = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| {
            let (mut v, mut f, mut esc) = (Vec::new(), String::new(), false);
            for c in l.chars() {
                if esc || !matches!(c, '\\' | ':') {
                    f.push(c);
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else {
                    v.push(std::mem::take(&mut f));
                }
            }
            v.push(f);
            v
        })
        .collect();
    Some(lines)
}

pub fn state() -> State {
    let Some(radio) = terse(&["radio", "wifi"]) else {
        return State::default();
    };
    let wired = terse(&["-f", "TYPE,STATE,CONNECTION", "device"])
        .unwrap_or_default()
        .into_iter()
        .find(|f| f.len() == 3 && f[0] == "ethernet" && f[1] == "connected")
        .map(|f| f[2].clone());
    let known: Vec<String> = terse(&["-f", "NAME,TYPE", "connection", "show"])
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.len() == 2 && f[1] == "802-11-wireless")
        .map(|f| f[0].clone())
        .collect();
    let list = [
        "-f",
        "IN-USE,SSID,SIGNAL,SECURITY",
        "device",
        "wifi",
        "list",
    ];
    let mut nets: Vec<Net> = Vec::new();
    for f in terse(&[&list[..], &["--rescan", "no"]].concat()).unwrap_or_default() {
        if f.len() != 4 || f[1].is_empty() {
            continue;
        }
        let n = Net {
            active: f[0] == "*",
            signal: f[2].parse().unwrap_or(0),
            secure: !f[3].is_empty() && f[3] != "--",
            known: known.contains(&f[1]),
            ssid: f[1].clone(),
        };
        match nets.iter_mut().find(|x| x.ssid == n.ssid) {
            Some(x) => {
                x.active |= n.active;
                x.signal = x.signal.max(n.signal);
            }
            None => nets.push(n),
        }
    }
    nets.sort_by_key(|n| (!n.active, std::cmp::Reverse(n.signal)));
    State {
        wifi: radio
            .first()
            .and_then(|f| f.first())
            .map(|r| r == "enabled"),
        wired,
        nets,
    }
}

/// `nmcli monitor`: a line on every change, for the front end's poll loop.
pub fn monitor() -> Option<Child> {
    Command::new("nmcli")
        .arg("monitor")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn nmcli(args: &[&str]) -> Command {
    let mut c = Command::new("nmcli");
    c.args(args);
    c
}

pub fn rescan(j: &mut Jobs) {
    let _ = j.run(&mut nmcli(&["device", "wifi", "rescan"]));
}

pub fn radio(j: &mut Jobs, on: bool) -> Result<(), String> {
    j.run(&mut nmcli(&[
        "radio",
        "wifi",
        if on { "on" } else { "off" },
    ]))
}

/// Join a network: a saved or open one directly; a new secured one in a
/// terminal on the desktop, where nmcli asks for its password.
pub fn connect(j: &mut Jobs, n: &Net) -> Result<(), String> {
    if n.known {
        j.run(&mut nmcli(&["connection", "up", "id", &n.ssid]))
    } else if !n.secure {
        j.run(&mut nmcli(&["device", "wifi", "connect", &n.ssid]))
    } else {
        let cmd = format!(
            "kitty --hold --title 'Join {0}' -e nmcli --ask device wifi connect {1}",
            n.ssid.replace('\'', ""),
            crate::sh(&n.ssid)
        );
        crate::exec(&cmd).map_err(|e| e.to_string())
    }
}

pub fn disconnect(j: &mut Jobs, n: &Net) -> Result<(), String> {
    j.run(&mut nmcli(&["connection", "down", "id", &n.ssid]))
}
