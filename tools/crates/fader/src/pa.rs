//! Synchronous PulseAudio-protocol client (served by pipewire-pulse) and the
//! parts of the mixer that live in the sound server: which device each
//! hardware strip and bus uses, and which app plays into which strip.

use std::ffi::{CStr, CString};
use std::io::{BufReader, Read};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use crate::mix::N;
use pulseaudio::protocol::{self as p, Command, CommandReply, TagStructReader};

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

const EVENT: u32 = 66;

/// The protocol version asked for. From 21 on the server lists every format a
/// sink, source or stream takes (the `pulseaudio` crate's MAX is 35), and the
/// crate rejects the whole reply for one encoding it does not know: an HDMI
/// sink offering Dolby TrueHD or DTS-HD (encodings 7 and 8) kept the mixer from
/// opening at all. Nothing here reads those lists or anything else added after
/// 20, so asking for 20 leaves them out of every reply.
const VERSION: u16 = 20;

pub struct Conn {
    s: BufReader<UnixStream>,
    v: u16,
    seq: u32,
    /// Set when the server reports that something changed.
    pub changed: bool,
}

impl Conn {
    pub fn open(name: &str) -> Res<Self> {
        let path = pulseaudio::socket_path_from_env()
            .ok_or("no PulseAudio socket (is pipewire-pulse running?)")?;
        let mut c = Conn {
            s: BufReader::new(UnixStream::connect(path)?),
            v: VERSION,
            seq: 0,
            changed: true,
        };
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|f| std::fs::read(f).ok())
            .unwrap_or_default();
        let auth = p::AuthParams {
            version: VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        };
        c.v = c
            .call::<p::AuthReply>(Command::Auth(auth))?
            .version
            .min(VERSION);
        let mut props = p::Props::new();
        props.set(p::Prop::ApplicationName, CString::new(name)?);
        c.call::<p::SetClientNameReply>(Command::SetClientName(props))?;
        Ok(c)
    }

    /// Open and subscribe to every change that affects the model.
    pub fn watch(name: &str) -> Res<Self> {
        use p::SubscriptionMask as M;
        let mut c = Self::open(name)?;
        let mask = M::SINK | M::SOURCE | M::SINK_INPUT | M::SOURCE_OUTPUT | M::SERVER;
        c.ack(Command::Subscribe(mask))?;
        Ok(c)
    }

    pub fn fd(&self) -> &UnixStream {
        self.s.get_ref()
    }

    /// Bytes already buffered, which poll(2) on the socket will not report.
    pub fn buffered(&self) -> bool {
        !self.s.buffer().is_empty()
    }

    /// Read one packet: (channel, payload). Channel u32::MAX is a command.
    pub fn packet(&mut self) -> Res<(u32, Vec<u8>)> {
        let d = p::read_descriptor(&mut self.s)?;
        let mut b = vec![0; d.length as usize];
        self.s.read_exact(&mut b)?;
        if d.channel == u32::MAX && b.len() >= 5 && be(&b[1..5]) == EVENT {
            self.changed = true;
        }
        Ok((d.channel, b))
    }

    /// Send a request and return its reply payload past the tag and sequence.
    fn exchange(&mut self, cmd: Command) -> Res<Vec<u8>> {
        self.seq += 1;
        p::write_command_message(self.s.get_mut(), self.seq, &cmd, self.v)?;
        loop {
            let (ch, b) = self.packet()?;
            if ch == u32::MAX && b.len() >= 10 && be(&b[6..10]) == self.seq {
                return match be(&b[1..5]) {
                    2 => Ok(b[10..].to_vec()),
                    _ => Err(format!("server refused {cmd:?}").into()),
                };
            }
        }
    }

    pub fn call<T: CommandReply>(&mut self, cmd: Command) -> Res<T> {
        let b = self.exchange(cmd)?;
        Ok(T::read(
            &mut TagStructReader::new(&mut &b[..], self.v),
            self.v,
        )?)
    }

    pub fn ack(&mut self, cmd: Command) -> Res<()> {
        self.exchange(cmd).map(drop)
    }
}

fn be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn prop(props: &p::Props, key: &CStr) -> String {
    props
        .get_bytes(key)
        .map(|b| String::from_utf8_lossy(b).trim_end_matches('\0').to_owned())
        .unwrap_or_default()
}

/// A stream's PipeWire node id.
fn id(props: &p::Props) -> u32 {
    prop(props, c"object.id").parse().unwrap_or(u32::MAX)
}

fn text(s: &Option<CString>) -> String {
    s.as_deref()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Clone, PartialEq)]
pub struct App {
    pub idx: u32,
    pub name: String,
    /// Strip the app plays into, or None when it goes straight to a device.
    pub strip: Option<usize>,
    /// When its stream went away. Kept for HOLD, so a stream that pauses
    /// and comes back (a phone over Bluetooth between songs) does not flicker.
    pub gone: Option<Instant>,
}

const HOLD: Duration = Duration::from_secs(15);

/// Device streams: Mic, In 2, In 3 capture and A1, A2, A3 playback.
/// Mic follows the default source unless told otherwise; the rest have no
/// device until one is picked (`fader.conf`).
const DEV: [&str; 6] = [
    "aos.hw1",
    "aos.hw2",
    "aos.hw3",
    "aos.a1.out",
    "aos.a2.out",
    "aos.a3.out",
];
const VIRT: [&str; 3] = ["aos.game", "aos.chat", "aos.music"];

/// A hardware device: server index, node name, description.
#[derive(Default, Clone, PartialEq)]
pub struct Dev {
    pub idx: u32,
    pub name: String,
    pub desc: String,
}

#[derive(Default, Clone, PartialEq)]
pub struct Model {
    pub apps: Vec<App>,
    /// Hardware outputs and inputs.
    pub outs: Vec<Dev>,
    pub ins: Vec<Dev>,
    /// (node id, device index) for each of DEV; device u32::MAX while unlinked.
    pub dev: [Option<(u32, u32)>; 6],
    /// The device picked for each of DEV (see `picks`).
    pub pick: [Pick; 6],
    /// Sink indexes of the virtual inputs.
    pub virt: [Option<u32>; 3],
    /// Card subtitles.
    pub sub: [String; N],
}

/// The DEV slot of a strip or bus that has a device to pick.
pub fn dev_slot(c: usize) -> Option<usize> {
    match c {
        0..3 => Some(c),
        6..9 => Some(c - 3),
        _ => None,
    }
}

impl Model {
    pub fn load(c: &mut Conn) -> Res<Self> {
        c.changed = false;
        let mut m = Model::default();
        for s in c.call::<p::SinkInfoList>(Command::GetSinkInfoList)? {
            let name = s.name.to_string_lossy();
            if let Some(i) = VIRT.iter().position(|v| *v == name) {
                m.virt[i] = Some(s.index);
            } else if !name.starts_with("aos.") {
                m.outs.push(Dev {
                    idx: s.index,
                    name: name.into_owned(),
                    desc: text(&s.description),
                });
            }
        }
        for s in c.call::<p::SourceInfoList>(Command::GetSourceInfoList)? {
            let name = s.name.to_string_lossy();
            if !name.starts_with("aos.") && s.monitor_of_sink_index.is_none() {
                m.ins.push(Dev {
                    idx: s.index,
                    name: name.into_owned(),
                    desc: text(&s.description),
                });
            }
        }
        for i in c.call::<p::SinkInputInfoList>(Command::GetSinkInputInfoList)? {
            let node = prop(&i.props, c"node.name");
            if let Some(d) = DEV.iter().position(|d| *d == node) {
                m.dev[d] = Some((id(&i.props), i.sink_index));
            } else if !node.starts_with("aos.") {
                let mut name = prop(&i.props, c"application.name");
                if name.is_empty() {
                    name = i.name.to_string_lossy().into_owned();
                }
                let strip = m
                    .virt
                    .iter()
                    .position(|s| *s == Some(i.sink_index))
                    .map(|s| s + 3);
                m.apps.push(App {
                    idx: i.index,
                    name,
                    strip,
                    gone: None,
                });
            }
        }
        for o in c.call::<p::SourceOutputInfoList>(Command::GetSourceOutputInfoList)? {
            let node = prop(&o.props, c"node.name");
            if let Some(d) = DEV.iter().position(|d| *d == node) {
                m.dev[d] = Some((id(&o.props), o.source_index));
            }
        }
        m.apps.sort_by(|a, b| a.name.cmp(&b.name));
        m.pick = picks();
        for c in 0..N {
            m.sub[c] = match (dev_slot(c), c) {
                (Some(d), _) => m.dev[d]
                    .and_then(|(_, dv)| m.list(d).iter().find(|x| x.idx == dv))
                    .map_or_else(
                        || match &m.pick[d] {
                            Pick::Dev(_, desc) => format!("{desc} (away)"),
                            _ => "No device".into(),
                        },
                        |x| x.desc.clone(),
                    ),
                (_, 3..6) => match m.apps.iter().filter(|a| a.strip == Some(c)).count() {
                    0 => "No apps".into(),
                    1 => "1 app".into(),
                    n => format!("{n} apps"),
                },
                _ => ["Agent OS Mic", "Agent OS B2", "Agent OS B3"][c - 9].into(),
            };
        }
        Ok(m)
    }
}

impl Model {
    /// Load again, holding apps that just went away (see `App::gone`).
    pub fn reload(&mut self, c: &mut Conn) -> Res<()> {
        let mut m = Self::load(c)?;
        let now = Instant::now();
        for a in &self.apps {
            if !m.apps.iter().any(|b| b.name == a.name) {
                m.apps.push(App {
                    gone: a.gone.or(Some(now)),
                    ..a.clone()
                });
            }
        }
        m.expire();
        m.apps.sort_by(|a, b| a.name.cmp(&b.name));
        *self = m;
        Ok(())
    }

    /// Drop held apps past HOLD; true if any went.
    pub fn expire(&mut self) -> bool {
        let n = self.apps.len();
        self.apps
            .retain(|a| a.gone.is_none_or(|t| t.elapsed() < HOLD));
        n != self.apps.len()
    }
}

impl Model {
    /// The devices DEV slot `d` can use.
    pub fn list(&self, d: usize) -> &[Dev] {
        if d < 3 { &self.ins } else { &self.outs }
    }

    /// What slot `d` can be set to: Default (Mic only), None, then every
    /// device, and a picked device that is away. Each with its label.
    pub fn choices(&self, d: usize) -> Vec<(Pick, String)> {
        let mut v = match d {
            0 => vec![(Pick::Auto, "Default".into()), (Pick::Off, "None".into())],
            A1 => vec![(Pick::Off, "None".into())],
            _ => vec![(Pick::Auto, "None".into())],
        };
        v.extend(
            self.list(d)
                .iter()
                .map(|x| (Pick::Dev(x.name.clone(), x.desc.clone()), x.desc.clone())),
        );
        if let Pick::Dev(n, desc) = &self.pick[d]
            && !self.list(d).iter().any(|x| x.name == *n)
        {
            v.push((self.pick[d].clone(), format!("{desc} (away)")));
        }
        v
    }
}

/// A DEV slot's device: Auto (Mic follows the default source; the rest have
/// none, and A1 gets the hardware default at the next `restore`), Off (none,
/// for Mic and A1), or a device by node name (with its description, shown
/// while it is away).
#[derive(Default, Clone, PartialEq, Debug)]
pub enum Pick {
    #[default]
    Auto,
    Off,
    Dev(String, String),
}

/// The picks, saved one per line in `~/.local/state/fader/devices`:
/// empty, `-`, or `node.name<TAB>description`.
pub fn picks() -> [Pick; 6] {
    let f = std::fs::read_to_string(crate::mix::state("devices")).unwrap_or_default();
    let mut l = f.lines();
    std::array::from_fn(|_| match l.next().unwrap_or_default() {
        "" => Pick::Auto,
        "-" => Pick::Off,
        x => {
            let (n, d) = x.split_once('\t').unwrap_or((x, x));
            Pick::Dev(n.into(), d.into())
        }
    })
}

fn save_picks(p: &[Pick; 6]) -> Res<()> {
    let s: String = p
        .iter()
        .map(|p| match p {
            Pick::Auto => "\n".into(),
            Pick::Off => "-\n".into(),
            Pick::Dev(n, d) => format!("{n}\t{d}\n"),
        })
        .collect();
    let path = crate::mix::state("devices");
    std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
    Ok(std::fs::write(path, s)?)
}

/// Point DEV stream `d` at its pick: the stream's `target.object` in the
/// default metadata, by node name, so WirePlumber links it whenever that
/// device is present (after a Bluetooth reconnect or a replug too) and leaves
/// it waiting otherwise (`fader.conf`). No device is a link to the silent
/// `aos.none` (playback) or `aos.none.src` (capture).
fn target(m: &Model, d: usize, pick: &Pick) -> Res<()> {
    let Some((node, _)) = m.dev[d] else {
        return Ok(());
    };
    let id = node.to_string();
    let mut md = std::process::Command::new("pw-metadata");
    match pick {
        Pick::Auto => md.args(["-d", &id, "target.object"]),
        Pick::Off => md.args([&id, "target.object", ["aos.none.src", "aos.none"][d / 3]]),
        Pick::Dev(n, _) => md.args([&id, "target.object", n]),
    };
    md.stdout(std::process::Stdio::null()).status()?;
    Ok(())
}

/// A1's DEV slot: the bus every app reaches through the default sink.
const A1: usize = 3;

/// The default sink is the mixer's Game strip, so every app plays through
/// the mixer, while A1 has a device to play the mix on; without one,
/// WirePlumber's own pick of the hardware. The default source is always
/// hardware. aos.* nodes have the lowest priority: while the engine is down,
/// WirePlumber falls back to hardware, and goes back to the configured
/// aos.game when it returns.
fn defaults(c: &mut Conn, m: &Model) -> Res<()> {
    let info: p::ServerInfo = c.call(Command::GetServerInfo)?;
    let mixer = matches!(m.pick[A1], Pick::Dev(..));
    if mixer && text(&info.default_sink_name) != VIRT[0] {
        c.ack(Command::SetDefaultSink(CString::new(VIRT[0])?))?;
    }
    for (key, name) in [
        ("default.configured.audio.sink", &info.default_sink_name),
        ("default.configured.audio.source", &info.default_source_name),
    ] {
        if text(name).starts_with("aos.") && !(mixer && key.ends_with("sink")) {
            std::process::Command::new("pw-metadata")
                .args(["-d", "0", key])
                .stdout(std::process::Stdio::null())
                .status()?;
        }
    }
    Ok(())
}

/// Changes that go through the sound server (the mix itself goes through
/// shared memory, see `fader::mix`).
pub enum Set {
    /// Send a strip's capture, or a bus's output, to a device (and remember it).
    Device(usize, Pick),
    /// Move an app into a virtual input, or straight to A1's device.
    App(u32, Option<usize>),
}

pub fn apply(c: &mut Conn, m: &Model, set: Set) -> Res<()> {
    match set {
        Set::Device(d, pick) => {
            let mut p = m.pick.clone();
            p[d] = pick.clone();
            save_picks(&p)?;
            target(m, d, &pick)?;
            if d == A1 {
                defaults(
                    c,
                    &Model {
                        pick: p,
                        ..m.clone()
                    },
                )?;
            }
            Ok(())
        }
        // Only an app's stream: never the engine's own loopbacks (a feedback loop).
        Set::App(index, _) if !m.apps.iter().any(|a| a.idx == index) => {
            Err(format!("no app stream {index}").into())
        }
        Set::App(index, to) => c.ack(Command::MoveSinkInput(p::MoveStreamParams {
            index: Some(index),
            device_index: to.and_then(|s| m.virt[s - 3]),
            device_name: to.is_none().then(|| match &m.pick[A1] {
                Pick::Dev(n, _) => CString::new(n.as_str()).unwrap_or_default(),
                _ => p::DEFAULT_SINK.to_owned(),
            }),
        })),
    }
}

/// Run when the engine starts (`fader.service`) and at login: once the
/// engine's streams are up, give A1 the hardware default if it never had a
/// device, point every device stream at its saved pick, and set the defaults
/// (`defaults`).
pub fn restore() -> Res<()> {
    // At login, or when the audio services restart together, the Pulse server
    // can come up after the engine: wait for it (5 s) rather than leave the
    // device streams unpointed.
    let mut c = Conn::open("fader");
    for _ in 0..50 {
        if c.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        c = Conn::open("fader");
    }
    let mut c = c?;
    let mut m = Model::load(&mut c)?;
    for _ in 0..50 {
        if m.dev.iter().all(Option::is_some) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        m = Model::load(&mut c)?;
    }
    if m.pick[A1] == Pick::Auto {
        let info: p::ServerInfo = c.call(Command::GetServerInfo)?;
        let sink = text(&info.default_sink_name);
        if let Some(x) = m.outs.iter().find(|x| x.name == sink).or(m.outs.first()) {
            m.pick[A1] = Pick::Dev(x.name.clone(), x.desc.clone());
            save_picks(&m.pick)?;
        }
    }
    for d in 0..DEV.len() {
        target(&m, d, &m.pick[d])?;
    }
    // The sound server forgets the forced period when it restarts.
    if crate::mix::Shared::open()?.low_latency() {
        crate::mix::apply_latency(true)?;
    }
    defaults(&mut c, &m)
}
