//! BlueZ state over D-Bus: the adapter and its devices, loaded once with
//! `GetManagedObjects` and kept current from BlueZ's signals.

use crate::dbus::{Arg, Bus, Msg, SIGNAL, Val};
use std::io;

pub const BLUEZ: &str = "org.bluez";
const PROPS: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub path: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
    pub discoverable: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dev {
    pub path: String,
    pub addr: String,
    /// Empty when the device never sent a name.
    pub name: String,
    pub icon: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    pub rssi: Option<i16>,
    pub battery: Option<u8>,
}

impl Dev {
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.addr
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bt {
    /// None when bluetoothd is not running or there is no adapter.
    pub adapter: Option<Adapter>,
    pub devs: Vec<Dev>,
}

impl Bt {
    /// Subscribe to BlueZ's signals, then load the current state.
    pub fn open(bus: &mut Bus) -> io::Result<Bt> {
        bus.watch(&format!("type='signal',sender='{BLUEZ}'"))?;
        bus.watch(&format!(
            "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{BLUEZ}'"
        ))?;
        Bt::load(bus)
    }

    pub fn load(bus: &mut Bus) -> io::Result<Bt> {
        let s = bus.call(
            BLUEZ,
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            &[],
        )?;
        let mut bt = Bt::default();
        for obj in bus.wait(s)?.arg(0).arr() {
            if let [path, ifaces] = obj.arr() {
                for (iface, props) in ifaces.dict() {
                    bt.apply(path.str().unwrap_or(""), iface, props);
                }
            }
        }
        Ok(bt)
    }

    /// Apply a signal; true when anything changed.
    pub fn update(&mut self, bus: &mut Bus, m: &Msg) -> io::Result<bool> {
        if m.kind != SIGNAL {
            return Ok(false);
        }
        let old = self.clone();
        match m.member.as_str() {
            // BlueZ came (new owner) or went: never start it again by asking.
            "NameOwnerChanged" if m.arg(2).str().is_some_and(|o| !o.is_empty()) => {
                *self = Bt::load(bus).unwrap_or_default()
            }
            "NameOwnerChanged" => *self = Bt::default(),
            "InterfacesAdded" => {
                let path = m.arg(0).str().unwrap_or("").to_owned();
                for (iface, props) in m.arg(1).dict() {
                    self.apply(&path, iface, props);
                }
            }
            "InterfacesRemoved" => {
                let path = m.arg(0).str().unwrap_or("");
                for iface in m.arg(1).arr() {
                    match iface.str() {
                        Some("org.bluez.Device1") => self.devs.retain(|d| d.path != path),
                        Some("org.bluez.Adapter1")
                            if self.adapter.as_ref().is_some_and(|a| a.path == path) =>
                        {
                            self.adapter = None
                        }
                        _ => {}
                    }
                }
            }
            "PropertiesChanged" => self.apply(&m.path, m.arg(0).str().unwrap_or(""), m.arg(1)),
            _ => {}
        }
        Ok(*self != old)
    }

    fn apply(&mut self, path: &str, iface: &str, props: &Val) {
        match iface {
            "org.bluez.Adapter1" => {
                // The first adapter wins; a second dongle is ignored.
                if self.adapter.as_ref().is_some_and(|a| a.path != path) {
                    return;
                }
                let a = self.adapter.get_or_insert_with(|| Adapter {
                    path: path.into(),
                    ..Adapter::default()
                });
                for (k, v) in props.dict() {
                    match k {
                        "Alias" => a.name = v.str().unwrap_or("").into(),
                        "Powered" => a.powered = v.bool().unwrap_or(false),
                        "Discovering" => a.discovering = v.bool().unwrap_or(false),
                        "Discoverable" => a.discoverable = v.bool().unwrap_or(false),
                        _ => {}
                    }
                }
            }
            "org.bluez.Device1" | "org.bluez.Battery1" => {
                let d = match self.devs.iter().position(|d| d.path == path) {
                    Some(i) => &mut self.devs[i],
                    None if iface == "org.bluez.Device1" => {
                        self.devs.push(Dev {
                            path: path.into(),
                            ..Dev::default()
                        });
                        self.devs.last_mut().unwrap()
                    }
                    None => return,
                };
                for (k, v) in props.dict() {
                    match k {
                        "Address" => d.addr = v.str().unwrap_or("").into(),
                        "Name" => d.name = v.str().unwrap_or("").into(),
                        "Icon" => d.icon = v.str().unwrap_or("").into(),
                        "Paired" => d.paired = v.bool().unwrap_or(false),
                        "Trusted" => d.trusted = v.bool().unwrap_or(false),
                        "Connected" => d.connected = v.bool().unwrap_or(false),
                        "RSSI" => d.rssi = v.int().map(|v| v as i16),
                        "Percentage" => d.battery = v.int().map(|v| v as u8),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// For the bar: None without an adapter, else (powered, devices connected).
    pub fn summary(&self) -> Option<(bool, usize)> {
        let a = self.adapter.as_ref()?;
        Some((a.powered, self.devs.iter().filter(|d| d.connected).count()))
    }
}

/// `Properties.Set` of a boolean on a BlueZ object.
pub fn set(bus: &mut Bus, path: &str, iface: &str, key: &str, v: bool) -> io::Result<u32> {
    bus.call(
        BLUEZ,
        path,
        PROPS,
        "Set",
        &[Arg::Str(iface), Arg::Str(key), Arg::VarBool(v)],
    )
}
