//! The Bluetooth tab: BlueZ through aosblue's own D-Bus client and model.
//!
//! To the page: `{"on":powered (null: no adapter),"scan":bool,"err":"..",
//! "devs":[["path","name","icon",paired,connected,battery or null],..]}` when
//! anything changes. From the page, text: `power`, `scan`, `dev <path>`
//! (connect or disconnect; pair first if new), `forget <path>`. Discovery
//! started here ends with the tab: BlueZ stops it when the client leaves.

use std::io;

use aosblue::bluez::{self, BLUEZ, Bt};
use aosblue::dbus::{Arg, Bus, ERROR, RETURN};

use crate::js;

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

struct Blue {
    bus: Bus,
    bt: Bt,
    /// Calls waiting for a reply: serial, device, and whether it is a Pair.
    calls: Vec<(u32, String, bool)>,
    err: String,
    dirty: bool,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let mut bus = Bus::system()?;
    let bt = Bt::open(&mut bus)?;
    Ok(Box::new(Blue {
        bus,
        bt,
        calls: Vec::new(),
        err: String::new(),
        dirty: true,
    }))
}

impl Blue {
    fn call(&mut self, path: &str, member: &str) {
        match self.bus.call(BLUEZ, path, DEVICE, member, &[]) {
            Ok(s) => self.calls.push((s, path.into(), member == "Pair")),
            Err(e) => self.err = format!("BlueZ: {e}"),
        }
    }
}

impl crate::Module for Blue {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.dirty = false;
        let a = self.bt.adapter.as_ref();
        let devs: Vec<String> = self
            .bt
            .devs
            .iter()
            .map(|d| {
                format!(
                    "[{},{},{},{},{},{}]",
                    js(&d.path),
                    js(d.label()),
                    js(&d.icon),
                    d.paired,
                    d.connected,
                    d.battery.map_or("null".into(), |b| b.to_string())
                )
            })
            .collect();
        vec![
            format!(
                r#"{{"on":{},"scan":{},"err":{},"devs":[{}]}}"#,
                a.map_or("null".into(), |a| a.powered.to_string()),
                a.is_some_and(|a| a.discovering),
                js(&self.err),
                devs.join(",")
            )
            .into_bytes(),
        ]
    }

    fn msg(&mut self, m: &[u8]) {
        let m = std::str::from_utf8(m).unwrap_or_default();
        let (k, path) = m.split_once(' ').unwrap_or((m, ""));
        let Some(a) = self.bt.adapter.clone() else {
            return;
        };
        self.err.clear();
        self.dirty = true;
        let r = match k {
            "power" => bluez::set(&mut self.bus, &a.path, ADAPTER, "Powered", !a.powered),
            "scan" => {
                let f = if a.discovering {
                    "StopDiscovery"
                } else {
                    "StartDiscovery"
                };
                self.bus.call(BLUEZ, &a.path, ADAPTER, f, &[])
            }
            "forget" => self
                .bus
                .call(BLUEZ, &a.path, ADAPTER, "RemoveDevice", &[Arg::Path(path)]),
            "dev" => {
                if let Some(d) = self.bt.devs.iter().find(|d| d.path == path) {
                    let f = match (d.connected, d.paired) {
                        (true, _) => "Disconnect",
                        (_, true) => "Connect",
                        _ => "Pair",
                    };
                    self.call(path, f);
                }
                return;
            }
            _ => return,
        };
        if let Err(e) = r {
            self.err = format!("BlueZ: {e}");
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        match self.bus.read() {
            Ok(ms) => {
                for m in ms {
                    if matches!(m.kind, RETURN | ERROR) {
                        let Some(i) = self.calls.iter().position(|c| c.0 == m.reply) else {
                            continue;
                        };
                        let (_, path, pair) = self.calls.remove(i);
                        if m.kind == ERROR {
                            self.err = m.arg(0).str().unwrap_or(&m.error).to_owned();
                        } else if pair {
                            // Paired: trust it so it reconnects by itself, then connect.
                            let _ = bluez::set(&mut self.bus, &path, DEVICE, "Trusted", true);
                            self.call(&path, "Connect");
                        }
                        self.dirty = true;
                    } else {
                        self.dirty |= self.bt.update(&mut self.bus, &m).unwrap_or(false);
                    }
                }
            }
            Err(e) => {
                let e = format!("BlueZ: {e}");
                if e != self.err {
                    (self.err, self.bt, self.dirty) = (e, Bt::default(), true);
                }
            }
        }
        if self.dirty {
            out.extend(self.hello());
        }
    }
}
