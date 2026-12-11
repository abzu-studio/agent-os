//! The settings tab: Agent OS Settings (`aosset`'s library) in the companion app.
//!
//! To the page, whenever it changes: `{"mons":[{"name","about","res","hz",
//! "scale","modes":[["WxH",[hz,..]],..],"vrr":[i,capable],"hdr":[on,capable],
//! "bright":percent or null}],"scales":[..],"vrrs":[names],"night":[mode,
//! kelvin],"nights":[names],"warm":[lo,hi],"sound":[[[names],in
//! use] for output and microphone] or null,"net":{"wifi":bool or null,"wired":
//! name or null,"nets":[[ssid,signal,secure,active,known],..]},"themes":
//! [[name,title,light,bg,fg,accent],..],"current":name,"auto":bool,"wall":bool,"agents":[[label,command,in use],..],"mods":
//! [[name,about,on],..],"picks":[[label,about,module],..],"picked":i or -1,"setup":bool,"hw":[what was detected],"pending":bool,"session":[on,apps],"cards":bool,"backup":[ready,set,
//! last,state,why],"power":[ready,profile,sleep,game,gaming],"update":[ready,summary,state,
//! release,[change,..],[[name,from,to],..],undo,signed],"profiles":[names],
//! "sleeps":[names],"a11y":[ready,text,contrast,still,safe,reader],"texts":[names],"pair":address,"devices":[[name,paired,id],..],"busy":bool,"err":".."}` (backup: module installed, destination
//! set, last success in epoch seconds or 0, "run"/"ok"/"fail"/"", why it failed;
//! power: module installed, indexes into profiles and sleeps, a game holds
//! performance, the gaming module is on; update: module installed, a line on
//! where it stands, scripts/update's state, the newer release or "", its
//! changes, package updates, can roll back, the release's tag is signed;
//! devices: paired companion devices, paired in epoch seconds, id in hex).
//! From the page, text: `res m i`, `rate m i`, `scale m i`, `vrr m i`,
//! `hdr m 0|1`, `bright m pct`, `night i`, `warm kelvin`, `dev slot i`,
//! `mixer`, `wifi 0|1`, `net i`, `theme i`, `mode 0|1` (1 light), `auto 0|1`,
//! `wall 0|1` (1 keybinds), `agent i`, `module i`, `install`, `rescan`, `session 0|1`, `cards 0|1`, `backup`,
//! `backup setup`, `profile i`, `sleep i`, `suspend`, `update check`,
//! `update run`, `update rollback`, `restart`, `forget id`, `text i`,
//! `a11y contrast|still|safe|reader 0|1`,
//! `pick i` (-1: no agent), `finish 0|1` (1: install what changed first):
//! [`aosset::Act`], same indexes. The setup tab (module `welcome`) is this
//! module too; `picks` are the agent modules its first step offers.

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::process::Child;
use std::time::{Duration, Instant};

use aosset::{Act, State, a11y, companion, display, net, night, power, themes};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::js;

struct Settings {
    st: State,
    /// `nmcli monitor`, a line on every network change.
    nm: Option<Child>,
    err: String,
    /// The address a new device opens.
    pair: String,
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
        pair: companion::address(),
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
                r#"{{"name":{},"about":{},"res":{},"hz":{},"scale":{},"modes":{modes},"vrr":[{},{}],"hdr":[{},{}],"bright":{}}}"#,
                js(&m.name),
                js(&m.about),
                js(&m.res),
                display::hz(m.hz),
                display::hz(m.scale),
                m.vrr,
                m.vrr_ok,
                m.hdr,
                m.hdr_ok,
                m.bright.map_or("null".into(), |b| b.to_string()),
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
        let agents =
            list(st.agents.iter().map(|(id, label, cmd)| {
                format!("[{},{},{}]", js(label), js(cmd), *id == st.agent)
            }));
        let mods = list(st.catalog.iter().map(|m| {
            format!(
                "[{},{},{}]",
                js(&m.name),
                js(&m.about),
                st.on.contains(&m.name)
            )
        }));
        let picks = list(st.picks.iter().map(|(i, l)| {
            let m = &st.catalog[*i];
            format!("[{},{},{}]", js(l), js(&m.about), js(&m.name))
        }));
        let hw = list(st.hw.iter().map(|(_, about)| js(about)));
        let has = |m: &str, l: &[String]| l.iter().any(|x| x == m);
        let ready = |m: &str| has(m, &st.on) && has(m, &st.applied);
        let b = &st.backup;
        let backup = format!(
            "[{},{},{},{},{}]",
            ready("backup"),
            b.set,
            b.last,
            js(&b.state),
            js(&b.why)
        );
        let u = &st.update;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let update = format!(
            "[{},{},{},{},{},{},{},{}]",
            ready("updates"),
            js(&u.summary(now)),
            js(&u.state),
            js(&u.release),
            list(u.os.iter().map(|c| js(c))),
            list(u.pkgs.iter().map(|p| list(p.iter().map(|x| js(x))))),
            u.undo,
            u.signed
        );
        let p = st.power;
        let power = format!(
            "[{},{},{},{},{}]",
            ready("power"),
            p.profile,
            p.sleep,
            p.game,
            has("gaming", &st.on)
        );
        let a = &st.a11y;
        let access = format!(
            "[{},{},{},{},{},{}]",
            ready("a11y"),
            a11y::text(a),
            a.contrast,
            a.still,
            a.safe,
            a.reader
        );
        let devices = list(
            st.devices
                .iter()
                .map(|d| format!("[{},{},\"{:016x}\"]", js(&d.name), d.when, d.id())),
        );
        format!(
            r#"{{"mons":{mons},"scales":{},"vrrs":{},"night":[{},{}],"nights":{},"warm":[{},{}],"sound":{sound},"net":{{"wifi":{},"wired":{},"nets":{nets}}},"themes":{th},"current":{},"auto":{},"wall":{},"agents":{agents},"mods":{mods},"picks":{picks},"picked":{},"setup":{},"hw":{hw},"pending":{},"session":[{},{}],"cards":{},"backup":{backup},"power":{power},"update":{update},"profiles":{},"sleeps":{},"a11y":{access},"texts":{},"pair":{},"devices":{devices},"busy":{},"err":{}}}"#,
            list(display::SCALES.iter().map(|s| display::hz(*s))),
            list(display::VRR.map(js)),
            st.night.mode,
            st.night.kelvin,
            list(night::MODES.map(js)),
            night::WARM.0,
            night::WARM.1,
            n.wifi.map_or("null".into(), |w| w.to_string()),
            n.wired.as_deref().map_or("null".into(), js),
            js(&st.current),
            st.auto,
            st.wall,
            st.picked().map_or(-1, |k| k as i64),
            st.setup,
            st.pending(),
            st.session.0,
            st.session.1,
            st.cards,
            list(power::NAMES.map(js)),
            list(power::SLEEPS.map(js)),
            list(a11y::TEXTS.map(js)),
            js(&self.pair),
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
            "res" | "rate" | "scale" | "vrr" | "hdr" | "bright" | "dev" => {
                let (Some(a), Some(b)) = (n(), n()) else {
                    return;
                };
                match cmd {
                    "res" => Act::Res(a, b),
                    "rate" => Act::Rate(a, b),
                    "scale" => Act::Scale(a, b),
                    "vrr" => Act::Vrr(a, b),
                    "hdr" => Act::Hdr(a, b == 1),
                    "bright" => Act::Bright(a, b.min(100) as u8),
                    _ => Act::Dev(a, b),
                }
            }
            "night" => Act::Night(n().unwrap_or(usize::MAX)),
            "warm" => Act::Warm(n().unwrap_or(0).min(u16::MAX as usize) as u16),
            "mixer" => Act::Mixer,
            "wifi" => Act::Wifi(n() == Some(1)),
            "net" => Act::Net(n().unwrap_or(usize::MAX)),
            "theme" => Act::Theme(n().unwrap_or(usize::MAX)),
            "mode" => Act::Mode(n() == Some(1)),
            "auto" => Act::Auto(n() == Some(1)),
            "wall" => Act::Wall(n() == Some(1)),
            "agent" => Act::Agent(n().unwrap_or(usize::MAX)),
            "module" => Act::Module(n().unwrap_or(usize::MAX)),
            "install" => Act::Install,
            "rescan" => Act::Rescan,
            "session" => Act::Session(n() == Some(1)),
            "cards" => Act::Cards(n() == Some(1)),
            "backup" if m == "backup setup" => Act::BackupSetup,
            "backup" => Act::Backup,
            "profile" => Act::Profile(n().unwrap_or(usize::MAX)),
            "sleep" => Act::Sleep(n().unwrap_or(usize::MAX)),
            "suspend" => Act::Suspend,
            "update" => match w.next() {
                Some("check") => Act::Check,
                Some("run") => Act::Update(false),
                Some("rollback") => Act::Update(true),
                _ => return,
            },
            "restart" => Act::Restart,
            "pick" => Act::Pick(w.next().and_then(|x| x.parse().ok()).unwrap_or(usize::MAX)),
            "finish" => Act::Finish(n() == Some(1)),
            "text" => Act::Text(n().unwrap_or(usize::MAX)),
            "a11y" => {
                let o = w
                    .next()
                    .and_then(|k| a11y::OPTS.into_iter().find(|o| o.key() == k));
                match (o, w.next()) {
                    (Some(o), Some(v)) => Act::A11y(o, v == "1"),
                    _ => return,
                }
            }
            "forget" => match m
                .split(' ')
                .nth(1)
                .and_then(|x| u64::from_str_radix(x, 16).ok())
            {
                Some(id) => Act::Forget(id),
                None => return,
            },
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
