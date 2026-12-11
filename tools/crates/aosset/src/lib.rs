//! Agent OS settings: what the Settings module (`aosset`) and the companion
//! app's settings tab show and change. Nothing here runs on its own: each
//! read is a call made while a front end is open.
//!
//! Choices that belong to the machine (monitor modes, modules) are written
//! to the host's files in the repo, `hosts/<name>/`, so a rebuild keeps them.
//! The rest already has an owner: sound devices are the mixer's picks,
//! networks are NetworkManager's, the theme is `scripts/theme`'s, session
//! restore is Hyprland's own config (see `session`), backups are
//! `scripts/backup`'s (see `backup`), power profiles `scripts/power`'s (see `power`),
//! updates `scripts/update`'s (see `update`), paired companion
//! devices aospad's (see `companion`), accessibility
//! `scripts/a11y`'s (see `a11y`). The first-run setup (module
//! `welcome`) walks a few of the sections one step at a time (see `welcome`).

pub mod a11y;
pub mod backup;
pub mod battery;
pub mod bright;
pub mod companion;
pub mod display;
pub mod host;
pub mod net;
pub mod night;
pub mod power;
pub mod session;
pub mod sound;
pub mod themes;
pub mod update;
pub mod welcome;

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// Per-user Agent OS state: theme, host, layers, the repo link.
pub fn aos() -> PathBuf {
    home().join(".config/agent-os")
}

/// The repo this machine was installed from.
pub fn repo() -> PathBuf {
    aos().join("repo")
}

/// One request on Hyprland's IPC socket, and its answer.
pub fn hypr(cmd: &str) -> io::Result<String> {
    let rt = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?)
        .join("hypr");
    let dir = match std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(s) => rt.join(s),
        None => std::fs::read_dir(&rt)?
            .flatten()
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .ok_or(io::ErrorKind::NotFound)?
            .path(),
    };
    let mut o = String::new();
    let mut s = UnixStream::connect(dir.join(".socket.sock"))?;
    s.write_all(cmd.as_bytes())?;
    s.read_to_string(&mut o)?;
    Ok(o)
}

/// Run a shell command through Hyprland, so it outlives the front end that
/// asked (a theme switch restarts the companion app; a terminal stays open).
pub fn exec(cmd: &str) -> io::Result<()> {
    hypr(&format!("dispatch hl.dsp.exec_cmd({})", lua(cmd))).map(drop)
}

/// A Lua string literal.
fn lua(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A shell word.
pub fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A JSON string literal.
pub fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Commands in flight (nmcli can take seconds), so the front end never blocks.
#[derive(Default)]
pub struct Jobs(Vec<Child>);

impl Jobs {
    pub fn run(&mut self, cmd: &mut Command) -> Result<(), String> {
        let c = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        self.0.push(c);
        Ok(())
    }

    pub fn busy(&self) -> bool {
        !self.0.is_empty()
    }

    /// Reap what finished: whether any did, and the error of one that failed.
    pub fn reap(&mut self) -> (bool, Option<String>) {
        let (mut done, mut err) = (false, None);
        self.0.retain_mut(|c| {
            let Ok(Some(st)) = c.try_wait() else {
                return true;
            };
            done = true;
            if !st.success() {
                let mut e = String::new();
                c.stderr.take().map(|mut s| s.read_to_string(&mut e));
                let e = e.trim().trim_start_matches("Error: ");
                err = Some(e.lines().next().unwrap_or("failed").to_owned());
            }
            false
        });
        (done, err)
    }
}

/// Something a front end asks for. Indexes are into the lists of [`State`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    /// Monitor, resolution (its fastest rate).
    Res(usize, usize),
    /// Monitor, rate of its current resolution.
    Rate(usize, usize),
    /// Monitor, index into [`display::SCALES`].
    Scale(usize, usize),
    /// Monitor, index into [`display::VRR`].
    Vrr(usize, usize),
    /// Monitor, HDR on.
    Hdr(usize, bool),
    /// Monitor, brightness in percent.
    Bright(usize, u8),
    /// Night light: index into [`night::MODES`].
    Night(usize),
    /// Night light warmth in kelvin.
    Warm(u16),
    /// Mixer slot ([`sound::OUT`] or [`sound::MIC`]), choice.
    Dev(usize, usize),
    Mixer,
    Wifi(bool),
    /// Join a network, or leave the one in use.
    Net(usize),
    Theme(usize),
    /// Light (true) or dark.
    Mode(bool),
    Auto(bool),
    /// The keybinds wallpaper (true) or Depth.
    Wall(bool),
    /// Use this agent of [`State::agents`] (Super+A, the bar, the palette).
    Agent(usize),
    /// Turn a module of the catalog on or off.
    Module(usize),
    Install,
    Rescan,
    /// Reopen apps at login, or not.
    Session(bool),
    /// Show the player and agent session cards on the desktop, or not.
    Cards(bool),
    /// Back up now.
    Backup,
    /// Set the backup destination and password (in a terminal on the desktop).
    BackupSetup,
    /// Power profile: index into [`power::PROFILES`].
    Profile(usize),
    /// Sleep when idle: index into [`power::SLEEP`].
    Sleep(usize),
    /// Sleep now.
    Suspend,
    /// Look for updates.
    Check,
    /// Update, or (true) roll the last update back, in a terminal on the desktop.
    Update(bool),
    Restart,
    /// Unpair a companion device, by [`companion::Device::id`].
    Forget(u64),
    /// First-run setup: make this agent module of [`State::picks`] the one
    /// installed and in use (`usize::MAX`: none).
    Pick(usize),
    /// Finish the first-run setup (true: install what changed first).
    Finish(bool),
    /// Text size: index into [`a11y::TEXT`].
    Text(usize),
    /// An accessibility switch, on or off.
    A11y(a11y::Opt, bool),
}

/// What the sections show. Each front end reads parts of it again when
/// its own event sources say they changed.
pub struct State {
    pub mons: Vec<display::Monitor>,
    pub sound: Option<sound::Sound>,
    pub net: net::State,
    pub themes: Vec<themes::Theme>,
    pub current: String,
    pub auto: bool,
    /// The wallpaper shows the keybinds rather than Depth.
    pub wall: bool,
    /// The AI agents installed (aosagent's registry): id, label, command.
    pub agents: Vec<(String, String, String)>,
    /// The id of the one in use.
    pub agent: String,
    /// Agents that come as modules: their index in `catalog`, and label.
    pub picks: Vec<(usize, String)>,
    /// The first-run setup is waiting ([`welcome::open`]).
    pub setup: bool,
    pub catalog: Vec<host::Module>,
    pub on: Vec<String>,
    pub applied: Vec<String>,
    /// Detected hardware layers and what was found ([`host::hardware`]).
    pub hw: Vec<(String, String)>,
    /// Session restore on, and how many apps it would reopen.
    pub session: (bool, usize),
    /// The live cards show (aoslive).
    pub cards: bool,
    pub backup: backup::Status,
    pub update: update::Status,
    pub devices: Vec<companion::Device>,
    pub night: night::Night,
    pub power: power::Power,
    pub a11y: a11y::A11y,
    pub jobs: Jobs,
}

impl State {
    /// `name`: the sound-server client name.
    pub fn load(name: &str) -> Self {
        bright::retry();
        let mut s = State {
            mons: display::monitors(),
            sound: sound::Sound::open(name),
            net: net::state(),
            themes: themes::list(),
            current: String::new(),
            auto: true,
            wall: false,
            agents: Vec::new(),
            agent: String::new(),
            picks: Vec::new(),
            setup: false,
            catalog: host::catalog(),
            on: Vec::new(),
            applied: Vec::new(),
            hw: host::hardware(),
            session: (true, 0),
            cards: true,
            backup: backup::status(),
            update: update::status(),
            devices: Vec::new(),
            night: night::load(),
            power: power::load(),
            a11y: a11y::A11y::default(),
            jobs: Jobs::default(),
        };
        s.picks = (s.catalog.iter().enumerate())
            .filter_map(|(i, m)| {
                Some((
                    i,
                    aosagent::all()
                        .iter()
                        .find(|a| a.id == m.name)?
                        .label
                        .clone(),
                ))
            })
            .collect();
        s.agent_os();
        s
    }

    /// What lives in ~/.config/agent-os (the theme, its schedule, the host's
    /// modules, the agent in use) and the paired companion devices.
    pub fn agent_os(&mut self) {
        self.agents = aosagent::all()
            .iter()
            .filter(|a| a.installed())
            .map(|a| (a.id.clone(), a.label.clone(), a.command(None).join(" ")))
            .collect();
        self.agent = aosagent::active().map(|a| a.id.clone()).unwrap_or_default();
        self.current = themes::current();
        self.auto = themes::auto();
        self.wall = themes::wall();
        self.on = host::modules();
        self.applied = host::applied();
        self.session = (session::on(), session::apps());
        self.cards = session::cards();
        self.backup = backup::status();
        self.update = update::status();
        self.devices = companion::list();
        self.setup = welcome::open();
        self.night = night::load();
        self.power = power::load();
        self.a11y = a11y::A11y::load();
    }

    /// The agent module picked in the first-run setup: index into `picks`.
    pub fn picked(&self) -> Option<usize> {
        self.picks
            .iter()
            .position(|(i, _)| self.on.contains(&self.catalog[*i].name))
    }

    pub fn light(&self) -> bool {
        self.themes
            .iter()
            .any(|t| t.name == self.current && t.light)
    }

    /// The catalog's modules that changed since the last full install, or
    /// hardware it has not set up (a new GPU, say).
    pub fn pending(&self) -> bool {
        let module = |l: &String| self.catalog.iter().any(|c| c.name == *l);
        let mut was: Vec<&String> = self.applied.iter().filter(|l| !module(l)).collect();
        let mut now: Vec<&String> = self.hw.iter().map(|h| &h.0).collect();
        was.sort();
        now.sort();
        self.catalog
            .iter()
            .any(|c| self.on.contains(&c.name) != self.applied.contains(&c.name))
            || !self.applied.is_empty() && was != now
    }

    pub fn act(&mut self, a: Act) -> Result<(), String> {
        let e = |e: io::Error| e.to_string();
        let mon = |m: usize| self.mons.get(m);
        let set = |x: &display::Monitor, r: display::Rule| display::set(&x.name, &r).map_err(e);
        let r = match a {
            Act::Res(m, i) => match mon(m).and_then(|x| Some((x, x.modes.get(i)?))) {
                Some((x, (res, rates))) => set(
                    x,
                    display::Rule {
                        res,
                        hz: rates[0],
                        ..x.rule()
                    },
                ),
                None => Ok(()),
            },
            Act::Rate(m, i) => match mon(m).and_then(|x| {
                let (_, rates) = x.modes.iter().find(|(r, _)| *r == x.res)?;
                Some((x, *rates.get(i)?))
            }) {
                Some((x, hz)) => set(x, display::Rule { hz, ..x.rule() }),
                None => Ok(()),
            },
            Act::Scale(m, i) => match (mon(m), display::SCALES.get(i)) {
                (Some(x), Some(&scale)) => set(x, display::Rule { scale, ..x.rule() }),
                _ => Ok(()),
            },
            Act::Vrr(m, vrr) => match mon(m) {
                Some(x) if vrr < display::VRR.len() => set(x, display::Rule { vrr, ..x.rule() }),
                _ => Ok(()),
            },
            Act::Hdr(m, hdr) => match mon(m) {
                Some(x) if x.hdr_ok => set(x, display::Rule { hdr, ..x.rule() }),
                _ => Ok(()),
            },
            Act::Bright(m, v) => match self.mons.get_mut(m) {
                Some(x) => bright::set(&x.name, v)
                    .map(|()| x.bright = Some(v.min(100)))
                    .map_err(e),
                None => Ok(()),
            },
            Act::Night(mode) if mode < night::MODES.len() => {
                night::save(night::Night { mode, ..self.night })
                    .and_then(|()| if mode > 0 { night::start() } else { Ok(()) })
                    .map_err(e)
            }
            Act::Warm(k) => night::save(night::Night {
                kelvin: k.clamp(night::WARM.0, night::WARM.1),
                ..self.night
            })
            .map_err(e),
            Act::Dev(slot, i) => self.sound.as_mut().map_or(Ok(()), |s| s.pick(slot, i)),
            // The mixer lives on the modules workspace, which starts it.
            Act::Mixer => hypr(r#"dispatch hl.dsp.focus({ workspace = "name:modules" })"#)
                .map(drop)
                .map_err(e),
            Act::Wifi(on) if self.net.wifi != Some(on) => net::radio(&mut self.jobs, on),
            Act::Net(i) => match self.net.nets.get(i) {
                Some(n) if n.active => net::disconnect(&mut self.jobs, n),
                Some(n) => net::connect(&mut self.jobs, n),
                None => Ok(()),
            },
            Act::Theme(i) => self
                .themes
                .get(i)
                .map_or(Ok(()), |t| themes::set(&t.name).map_err(e)),
            Act::Mode(light) if light != self.light() => themes::toggle().map_err(e),
            Act::Auto(on) if on != self.auto => themes::set_auto(on).map_err(e),
            Act::Wall(keys) => themes::set_wall(keys).map_err(e),
            Act::Agent(i) => match self.agents.get(i) {
                Some((id, ..)) => std::fs::write(aos().join("agent"), format!("{id}\n")).map_err(e),
                None => Ok(()),
            },
            Act::Module(i) => match self.catalog.get(i) {
                Some(m) => host::set(&m.name, !self.on.contains(&m.name)).map_err(e),
                None => Ok(()),
            },
            Act::Install => host::apply().map_err(e),
            Act::Rescan => {
                net::rescan(&mut self.jobs);
                Ok(())
            }
            Act::Session(on) => session::set(on).map_err(e),
            Act::Cards(on) => session::set_cards(on).map_err(e),
            Act::Backup => backup::now().map_err(e),
            Act::BackupSetup => backup::setup().map_err(e),
            Act::Profile(i) => power::set(i).map_err(e),
            Act::Sleep(i) => power::sleep(i).map_err(e),
            Act::Suspend => power::suspend().map_err(e),
            Act::Check => update::check().map_err(e),
            Act::Update(undo) => update::run(undo).map_err(e),
            Act::Restart => update::restart().map_err(e),
            Act::Forget(i) => companion::forget(i).map_err(e),
            Act::Pick(p) => self.pick(p).map_err(e),
            Act::Finish(install) => (if install && self.pending() {
                host::apply()
            } else {
                Ok(())
            })
            .and_then(|()| std::fs::write(welcome::done(), ""))
            .map_err(e),
            Act::Text(i) => a11y::set_text(i).map_err(e),
            Act::A11y(o, on) => a11y::set(o, on).map_err(e),
            Act::Wifi(_) | Act::Mode(_) | Act::Auto(_) | Act::Night(_) => Ok(()),
        };
        match a {
            Act::Res(..) | Act::Rate(..) | Act::Scale(..) | Act::Vrr(..) | Act::Hdr(..) => {
                self.mons = display::monitors()
            }
            Act::Module(_)
            | Act::Agent(_)
            | Act::Auto(_)
            | Act::Wall(_)
            | Act::Session(_)
            | Act::Cards(_)
            | Act::Backup
            | Act::Forget(_)
            | Act::Pick(_)
            | Act::Finish(_)
            | Act::Night(_)
            | Act::Warm(_)
            | Act::Profile(_)
            | Act::Sleep(_)
            | Act::Text(_)
            | Act::A11y(..) => self.agent_os(),
            _ => {}
        }
        r
    }

    fn pick(&self, p: usize) -> io::Result<()> {
        for (k, (i, _)) in self.picks.iter().enumerate() {
            host::set(&self.catalog[*i].name, k == p)?;
        }
        let f = aos().join("agent");
        match self.picks.get(p) {
            Some((i, _)) => std::fs::write(f, format!("{}\n", self.catalog[*i].name)),
            None => std::fs::remove_file(f).or_else(|e| match e.kind() {
                io::ErrorKind::NotFound => Ok(()),
                _ => Err(e),
            }),
        }
    }

    /// Reap finished commands; true if any did (read the networks again).
    pub fn reap(&mut self) -> (bool, Option<String>) {
        let r = self.jobs.reap();
        if r.0 {
            self.net = net::state();
        }
        r
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quoting() {
        assert_eq!(super::sh("it's"), r"'it'\''s'");
        assert_eq!(super::lua(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(super::js("a\"\n"), r#""a\"\u000a""#);
    }
}
