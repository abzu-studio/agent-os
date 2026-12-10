//! The settings tab: Agent OS Settings (`aosset`'s library) in the companion app.
//!
//! To the page, whenever it changes: `{"mons":[{"name","about","res","hz",
//! "scale","modes":[["WxH",[hz,..]],..]}],"scales":[..],"sound":[[[names],in
//! use] for output and microphone] or null,"net":{"wifi":bool or null,"wired":
//! name or null,"nets":[[ssid,signal,secure,active,known],..]},"themes":
//! [[name,title,light,bg,fg,accent],..],"current":name,"auto":bool,"mods":
//! [[name,about,on],..],"pending":bool,"session":[on,apps],"backup":[ready,set,
//! last,state,why],"busy":bool,"err":".."}` (backup: module installed, destination
//! set, last success in epoch seconds or 0, "run"/"ok"/"fail"/"", why it failed).
//! From the page, text: `res m i`, `rate m i`, `scale m i`, `dev slot i`,
//! `mixer`, `wifi 0|1`, `net i`, `theme i`, `mode 0|1` (1 light), `auto 0|1`,
//! `module i`, `install`, `rescan`, `session 0|1`, `backup`, `backup setup`:
//! [`aosset::Act`], same indexes.

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::process::Child;
use std::time::{Duration, Instant};

use aosset::{Act, State, display, net, themes};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::js;

struct Settings {
    st: State,
    /// `nmcli monitor`, a line on every network change.
    nm: Option<Child>,
    err: String,
    sent: Vec<u8>,
    /// When to read the monitors and the Agent OS state again.
    slow: Instant,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let mut st = State::load("aospad");
    net::rescan(&mut st.jobs);
    Ok(Box::new(Settings {
        st,
        nm: net::monitor(),
        err: String::new(),
        sent: Vec::new(),
        slow: Instant::now() + Duration::from_secs(2),
    }))
}

/// Ready to read without blocking.
fn ready(fd: impl AsFd) -> bool {
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&now)).is_ok_and(|n| n > 0)
}

fn list(v: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", v.into_iter().collect::<Vec<_>>().join(","))
}

impl Settings {
    fn json(&self) -> Vec<u8> {
        let st = &self.st;
        let mons = list(st.mons.iter().map(|m| {
            let modes = list(m.modes.iter().map(|(r, hz)| {
                format!("[{},{}]", js(r), list(hz.iter().map(|h| display::hz(*h))))
            }));
            format!(
                r#"{{"name":{},"about":{},"res":{},"hz":{},"scale":{},"modes":{modes}}}"#,
                js(&m.name),
                js(&m.about),
                js(&m.res),
                display::hz(m.hz),
                display::hz(m.scale),
            )
        }));
        let sound = st.sound.as_ref().map_or("null".into(), |s| {
            list([aosset::sound::OUT, aosset::sound::MIC].map(|d| {
                let (c, on) = s.choices(d);
                format!("[{},{on}]", list(c.iter().map(|x| js(x))))
            }))
        });
        let n = &st.net;
        let nets = list(n.nets.iter().map(|x| {
            format!(
                "[{},{},{},{},{}]",
                js(&x.ssid),
                x.signal,
                x.secure,
                x.active,
                x.known
            )
        }));
        let hex = |c: u32| js(&format!("#{c:06x}"));
        let th = list(st.themes.iter().map(|t| {
            format!(
                "[{},{},{},{},{},{}]",
                js(&t.name),
                js(&themes::title(&t.name)),
                t.light,
                hex(t.bg),
                hex(t.fg),
                hex(t.accent)
            )
        }));
        let mods = list(st.catalog.iter().map(|m| {
            format!(
                "[{},{},{}]",
                js(&m.name),
                js(&m.about),
                st.on.contains(&m.name)
            )
        }));
        let has = |l: &[String]| l.iter().any(|m| m == "backup");
        let b = &st.backup;
        let backup = format!(
            "[{},{},{},{},{}]",
            has(&st.on) && has(&st.applied),
            b.set,
            b.last,
            js(&b.state),
            js(&b.why)
        );
        format!(
            r#"{{"mons":{mons},"scales":{},"sound":{sound},"net":{{"wifi":{},"wired":{},"nets":{nets}}},"themes":{th},"current":{},"auto":{},"mods":{mods},"pending":{},"session":[{},{}],"backup":{backup},"busy":{},"err":{}}}"#,
            list(display::SCALES.iter().map(|s| display::hz(*s))),
            n.wifi.map_or("null".into(), |w| w.to_string()),
            n.wired.as_deref().map_or("null".into(), js),
            js(&st.current),
            st.auto,
            st.pending(),
            st.session.0,
            st.session.1,
            st.jobs.busy(),
            js(&self.err),
        )
        .into_bytes()
    }
}

impl crate::Module for Settings {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.sent = self.json();
        vec![self.sent.clone()]
    }

    fn msg(&mut self, m: &[u8]) {
        let m = std::str::from_utf8(m).unwrap_or_default();
        let mut w = m.split(' ');
        let cmd = w.next().unwrap_or_default();
        let mut n = || w.next().and_then(|x| x.parse::<usize>().ok());
        let a = match cmd {
            "res" | "rate" | "scale" | "dev" => {
                let (Some(a), Some(b)) = (n(), n()) else {
                    return;
                };
                match cmd {
                    "res" => Act::Res(a, b),
                    "rate" => Act::Rate(a, b),
                    "scale" => Act::Scale(a, b),
                    _ => Act::Dev(a, b),
                }
            }
            "mixer" => Act::Mixer,
            "wifi" => Act::Wifi(n() == Some(1)),
            "net" => Act::Net(n().unwrap_or(usize::MAX)),
            "theme" => Act::Theme(n().unwrap_or(usize::MAX)),
            "mode" => Act::Mode(n() == Some(1)),
            "auto" => Act::Auto(n() == Some(1)),
            "module" => Act::Module(n().unwrap_or(usize::MAX)),
            "install" => Act::Install,
            "rescan" => Act::Rescan,
            "session" => Act::Session(n() == Some(1)),
            "backup" if m == "backup setup" => Act::BackupSetup,
            "backup" => Act::Backup,
            _ => return,
        };
        self.err = self.st.act(a).err().unwrap_or_default();
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let st = &mut self.st;
        if let Some(s) = &mut st.sound
            && s.pump().is_none()
        {
            st.sound = None;
        }
        if let Some(o) = self.nm.as_mut().and_then(|c| c.stdout.as_mut())
            && ready(&*o)
        {
            let mut b = [0; 4096];
            if o.read(&mut b).is_ok_and(|n| n > 0) {
                st.net = net::state();
            } else {
                self.nm = None;
            }
        }
        if let Some(e) = st.reap().1 {
            self.err = e;
        }
        // Monitors and ~/.config/agent-os change from the desktop too.
        if self.slow <= Instant::now() {
            self.slow = Instant::now() + Duration::from_secs(2);
            st.mons = display::monitors();
            st.agent_os();
        }
        let j = self.json();
        if j != self.sent {
            self.sent.clone_from(&j);
            out.push(j);
        }
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        if let Some(c) = &mut self.nm {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
