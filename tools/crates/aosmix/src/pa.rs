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
            v: p::MAX_VERSION,
            seq: 0,
            changed: true,
        };
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|f| std::fs::read(f).ok())
            .unwrap_or_default();
        let auth = p::AuthParams {
            version: p::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        };
        c.v = c
            .call::<p::AuthReply>(Command::Auth(auth))?
            .version
            .min(p::MAX_VERSION);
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
    /// and comes back (an iPad over Bluetooth between songs) does not flicker.
    pub gone: Option<Instant>,
}

const HOLD: Duration = Duration::from_secs(15);

/// Device streams: Mic, In 2, In 3 capture and A1, A2, A3 playback.
const DEV: [&str; 6] = [
    "aos.hw1",
    "aos.hw2",
    "aos.hw3",
    "aos.a1.out",
    "aos.a2.out",
    "aos.a3.out",
];
const VIRT: [&str; 3] = ["aos.game", "aos.chat", "aos.music"];

#[derive(Default, Clone, PartialEq)]
pub struct Model {
    pub apps: Vec<App>,
    /// Hardware outputs and inputs: (index, description).
    pub outs: Vec<(u32, String)>,
    pub ins: Vec<(u32, String)>,
    /// (stream, device) for each of DEV; device u32::MAX while unlinked.
    pub dev: [Option<(u32, u32)>; 6],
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
                m.outs.push((s.index, text(&s.description)));
            }
        }
        for s in c.call::<p::SourceInfoList>(Command::GetSourceInfoList)? {
            if !s.name.to_string_lossy().starts_with("aos.") && s.monitor_of_sink_index.is_none() {
                m.ins.push((s.index, text(&s.description)));
            }
        }
        for i in c.call::<p::SinkInputInfoList>(Command::GetSinkInputInfoList)? {
            let node = prop(&i.props, c"node.name");
            if let Some(d) = DEV.iter().position(|d| *d == node) {
                m.dev[d] = Some((i.index, i.sink_index));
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
                m.dev[d] = Some((o.index, o.source_index));
            }
        }
        m.apps.sort_by(|a, b| a.name.cmp(&b.name));
        for c in 0..N {
            m.sub[c] = match (dev_slot(c), c) {
                (Some(d), _) => {
                    let l = if d < 3 { &m.ins } else { &m.outs };
                    m.dev[d]
                        .and_then(|(_, dv)| l.iter().find(|x| x.0 == dv))
                        .map_or("No device".into(), |x| x.1.clone())
                }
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

/// Changes that go through the sound server (the mix itself goes through
/// shared memory, see `aosmix::mix`).
pub enum Set {
    /// Send a strip's capture, or a bus's output, to the next device.
    Device(usize),
    /// Move an app into a virtual input, or back to the default device.
    App(u32, Option<usize>),
}

pub fn apply(c: &mut Conn, m: &Model, set: Set) -> Res<()> {
    match set {
        Set::Device(d) => {
            let list = if d < 3 { &m.ins } else { &m.outs };
            let Some((index, dev)) = m.dev[d] else {
                return Ok(());
            };
            let i = list
                .iter()
                .position(|x| x.0 == dev)
                .map_or(0, |i| (i + 1) % list.len().max(1));
            let Some(&(next, _)) = list.get(i) else {
                return Ok(());
            };
            let mv = p::MoveStreamParams {
                index: Some(index),
                device_index: Some(next),
                device_name: None,
            };
            c.ack(if d < 3 {
                Command::MoveSourceOutput(mv)
            } else {
                Command::MoveSinkInput(mv)
            })
        }
        Set::App(index, to) => c.ack(Command::MoveSinkInput(p::MoveStreamParams {
            index: Some(index),
            device_index: to.and_then(|s| m.virt[s - 3]),
            device_name: to.is_none().then(|| p::DEFAULT_SINK.to_owned()),
        })),
    }
}

/// An aos.* default sink or source would feed a bus back into itself: put
/// the hardware back. Run at login: `aosmix --restore`.
pub fn restore() -> Res<()> {
    let mut c = Conn::open("aosmix")?;
    let m = Model::load(&mut c)?;
    let info: p::ServerInfo = c.call(Command::GetServerInfo)?;
    let virt = |n: &Option<CString>| text(n).starts_with("aos.");
    if virt(&info.default_sink_name)
        && let Some(&(i, _)) = m.outs.first()
    {
        let name = c
            .call::<p::SinkInfo>(Command::GetSinkInfo(p::GetSinkInfo {
                index: Some(i),
                ..Default::default()
            }))?
            .name;
        c.ack(Command::SetDefaultSink(name))?;
    }
    if virt(&info.default_source_name)
        && let Some(&(i, _)) = m.ins.first()
    {
        let name = c
            .call::<p::SourceInfo>(Command::GetSourceInfo(p::GetSourceInfo {
                index: Some(i),
                ..Default::default()
            }))?
            .name;
        c.ack(Command::SetDefaultSource(name))?;
    }
    Ok(())
}
