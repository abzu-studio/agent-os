//! Synchronous PulseAudio-protocol client (served by pipewire-pulse) and the
//! mixer model built from it. The strips and buses themselves are PipeWire
//! nodes declared in `pipewire.conf.d/cosmix.conf`; this only reads and
//! steers them, so routing keeps working with the window closed.

use std::ffi::{CStr, CString};
use std::io::{BufReader, Read};
use std::os::unix::net::UnixStream;

use pulseaudio::protocol::{
    self as p, ChannelVolume, Command, CommandReply, TagStructReader, Volume,
    stream::{BufferAttr, StreamFlags},
};

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Strip keys (node `cos.<key>`) and labels. The first four are inputs that
/// route to the buses; the last two are the buses.
pub const STRIPS: [(&str, &str); 6] = [
    ("voice", "Mic"),
    ("game", "Game"),
    ("chat", "Chat"),
    ("music", "Music"),
    ("a", "Phones"),
    ("b", "Stream"),
];
pub const INPUTS: usize = 4;
const NORM: f32 = 65536.0;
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

fn level(cv: &ChannelVolume) -> f32 {
    cv.channels()
        .iter()
        .map(|v| v.as_u32() as f32 / NORM)
        .fold(0.0, f32::max)
}

fn volume(v: f32) -> ChannelVolume {
    let mut cv = ChannelVolume::empty();
    for _ in 0..2 {
        cv.push(Volume::from_u32_clamped((v.clamp(0.0, 1.0) * NORM) as u32));
    }
    cv
}

#[derive(Default, Clone, PartialEq)]
pub struct Strip {
    pub sink: Option<u32>,
    pub monitor: Option<u32>,
    /// Fader position 0..1 (PulseAudio's cubic volume scale, 1 = 0 dB).
    pub vol: f32,
    pub mute: bool,
    /// Route loopback stream to bus A / B: (sink-input index, on).
    pub route: [Option<(u32, bool)>; 2],
    pub sub: String,
}

#[derive(Clone, PartialEq)]
pub struct App {
    pub idx: u32,
    pub name: String,
    /// Strip the app plays into, or None when it goes straight to a device.
    pub strip: Option<usize>,
}

#[derive(Default, Clone, PartialEq)]
pub struct Model {
    pub strips: [Strip; 6],
    pub apps: Vec<App>,
    /// Hardware outputs and inputs: (index, description).
    pub outs: Vec<(u32, String)>,
    pub ins: Vec<(u32, String)>,
    /// Bus A's output stream and the Mic strip's capture stream: (stream, device).
    pub a_out: Option<(u32, u32)>,
    pub mic_in: Option<(u32, u32)>,
}

impl Model {
    pub fn load(c: &mut Conn) -> Res<Self> {
        c.changed = false;
        let mut m = Model::default();
        for s in c.call::<p::SinkInfoList>(Command::GetSinkInfoList)? {
            let name = s.name.to_string_lossy();
            match STRIPS
                .iter()
                .position(|k| name.strip_prefix("cos.") == Some(k.0))
            {
                Some(i) => {
                    m.strips[i] = Strip {
                        sink: Some(s.index),
                        monitor: s.monitor_source_index,
                        vol: level(&s.cvolume),
                        mute: s.muted,
                        ..Default::default()
                    }
                }
                None if !name.starts_with("cos.") => m.outs.push((s.index, text(&s.description))),
                None => {}
            }
        }
        for s in c.call::<p::SourceInfoList>(Command::GetSourceInfoList)? {
            let name = s.name.to_string_lossy();
            if !name.starts_with("cos.") && s.monitor_of_sink_index.is_none() {
                m.ins.push((s.index, text(&s.description)));
            }
        }
        for i in c.call::<p::SinkInputInfoList>(Command::GetSinkInputInfoList)? {
            let node = prop(&i.props, c"node.name");
            if node == "cos.a.out" {
                m.a_out = Some((i.index, i.sink_index));
            } else if let Some((k, bus)) = node.strip_prefix("cos.").and_then(|n| n.split_once('.'))
            {
                if let (Some(s), Some(b)) = (
                    STRIPS.iter().position(|x| x.0 == k),
                    ["a", "b"].iter().position(|x| *x == bus),
                ) {
                    m.strips[s].route[b] = Some((i.index, !i.muted));
                }
            } else if !node.starts_with("cos.") {
                let mut name = prop(&i.props, c"application.name");
                if name.is_empty() {
                    name = i.name.to_string_lossy().into_owned();
                }
                let strip = m.strips[..INPUTS]
                    .iter()
                    .position(|s| s.sink == Some(i.sink_index));
                m.apps.push(App {
                    idx: i.index,
                    name,
                    strip,
                });
            }
        }
        for o in c.call::<p::SourceOutputInfoList>(Command::GetSourceOutputInfoList)? {
            if prop(&o.props, c"node.name") == "cos.voice.src" {
                m.mic_in = Some((o.index, o.source_index));
            }
        }
        m.apps.sort_by(|a, b| a.name.cmp(&b.name));
        let find = |l: &[(u32, String)], i: Option<(u32, u32)>| {
            i.and_then(|(_, d)| l.iter().find(|x| x.0 == d))
                .map(|x| x.1.clone())
                .unwrap_or_else(|| "No device".into())
        };
        m.strips[0].sub = find(&m.ins, m.mic_in);
        for s in 1..INPUTS {
            let n = m.apps.iter().filter(|a| a.strip == Some(s)).count();
            m.strips[s].sub = match n {
                0 => "No apps".into(),
                1 => "1 app".into(),
                n => format!("{n} apps"),
            };
        }
        m.strips[4].sub = find(&m.outs, m.a_out);
        m.strips[5].sub = "Claude OS Mic".into();
        Ok(m)
    }
}

/// Changes the window can ask for.
pub enum Set {
    Vol(usize, f32),
    Mute(usize),
    Route(usize, usize),
    /// Send the Mic strip's capture, or bus A's output, to the next device.
    Device(usize),
    /// Move an app into a strip, or back to the default device.
    App(u32, Option<usize>),
}

pub fn apply(c: &mut Conn, m: &Model, set: Set) -> Res<()> {
    let sink = |s: usize| {
        m.strips[s]
            .sink
            .ok_or("strip is missing; is cosmix.conf loaded?")
    };
    match set {
        Set::Vol(s, v) => c.ack(Command::SetSinkVolume(p::SetDeviceVolumeParams {
            device_index: Some(sink(s)?),
            device_name: None,
            volume: volume(v),
        })),
        Set::Mute(s) => c.ack(Command::SetSinkMute(p::SetDeviceMuteParams {
            device_index: Some(sink(s)?),
            device_name: None,
            mute: !m.strips[s].mute,
        })),
        Set::Route(s, b) => match m.strips[s].route[b] {
            Some((index, on)) => c.ack(Command::SetSinkInputMute(p::SetStreamMuteParams {
                index,
                mute: on,
            })),
            None => Ok(()),
        },
        Set::Device(s) => {
            let (list, cur) = if s == 0 {
                (&m.ins, m.mic_in)
            } else {
                (&m.outs, m.a_out)
            };
            let Some((index, dev)) = cur else {
                return Ok(());
            };
            let i = list
                .iter()
                .position(|d| d.0 == dev)
                .map_or(0, |i| (i + 1) % list.len().max(1));
            let Some(&(next, _)) = list.get(i) else {
                return Ok(());
            };
            let mv = p::MoveStreamParams {
                index: Some(index),
                device_index: Some(next),
                device_name: None,
            };
            c.ack(if s == 0 {
                Command::MoveSourceOutput(mv)
            } else {
                Command::MoveSinkInput(mv)
            })
        }
        Set::App(index, to) => c.ack(Command::MoveSinkInput(p::MoveStreamParams {
            index: Some(index),
            device_index: to.map(sink).transpose()?,
            device_name: to.is_none().then(|| p::DEFAULT_SINK.to_owned()),
        })),
    }
}

/// Peak meters: one 30 Hz peak-detect record stream per strip monitor.
pub struct Meters {
    pub c: Conn,
    chans: Vec<(u32, usize)>,
}

impl Meters {
    pub fn open(m: &Model) -> Res<Self> {
        let mut me = Meters {
            c: Conn::open("cosmix meters")?,
            chans: Vec::new(),
        };
        let mut map = p::ChannelMap::default();
        map.push(p::ChannelPosition::Mono);
        for (i, s) in m.strips.iter().enumerate() {
            let Some(src) = s.monitor else { continue };
            let r: p::CreateRecordStreamReply =
                me.c.call(Command::CreateRecordStream(p::RecordStreamParams {
                    sample_spec: p::SampleSpec {
                        format: p::SampleFormat::Float32Le,
                        channels: 1,
                        sample_rate: 30,
                    },
                    channel_map: map,
                    source_index: Some(src),
                    buffer_attr: BufferAttr {
                        max_length: u32::MAX,
                        fragment_size: 4,
                        ..Default::default()
                    },
                    flags: StreamFlags {
                        peak_detect: true,
                        adjust_latency: true,
                        no_move: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }))?;
            me.chans.push((r.channel, i));
        }
        Ok(me)
    }

    /// Read one packet: (strip, peak) when it is a meter reading.
    pub fn read(&mut self) -> Res<Option<(usize, f32)>> {
        let (ch, b) = self.c.packet()?;
        let strip = self.chans.iter().find(|x| x.0 == ch).map(|x| x.1);
        let peak = b
            .rchunks_exact(4)
            .next()
            .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]).abs().min(1.0));
        Ok(strip.zip(peak))
    }
}

fn state_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(Into::into)
        .unwrap_or_else(|| {
            std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    base.join("cosmix")
}

/// Remember faders, mutes and routes: `key vol mute routeA routeB` per strip.
pub fn save(m: &Model) {
    let mut out = String::new();
    for ((k, _), s) in STRIPS.iter().zip(&m.strips) {
        let r = |b: usize| s.route[b].map_or(0, |x| x.1 as u8);
        out += &format!("{k} {:.4} {} {} {}\n", s.vol, s.mute as u8, r(0), r(1));
    }
    let path = state_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    if let Err(e) = std::fs::write(&path, out) {
        eprintln!("cosmix: {}: {e}", path.display());
    }
}

/// Apply the saved state (or safe defaults) once PipeWire has created the
/// strips. Run at login: `cosmix --restore`.
pub fn restore() -> Res<()> {
    let mut c = Conn::open("cosmix")?;
    let mut m = Model::load(&mut c)?;
    for _ in 0..40 {
        if m.strips.iter().all(|s| s.sink.is_some())
            && m.strips[..INPUTS].iter().all(|s| s.route[1].is_some())
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        m = Model::load(&mut c)?;
    }
    // A cos.* default would feed bus A back into itself: fall back to hardware.
    let info: p::ServerInfo = c.call(Command::GetServerInfo)?;
    let virt = |n: &Option<CString>| text(n).starts_with("cos.");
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
    let saved = std::fs::read_to_string(state_path()).unwrap_or_default();
    for (i, (k, _)) in STRIPS.iter().enumerate() {
        // Defaults: everything at 0 dB, inputs to the phones, only the mic to the stream.
        let mut f = [1.0, 0.0, (i != 0) as u8 as f32, (i == 0) as u8 as f32];
        if let Some(l) = saved.lines().find(|l| l.split(' ').next() == Some(k)) {
            for (d, v) in f.iter_mut().zip(l.split(' ').skip(1)) {
                *d = v.parse().unwrap_or(*d);
            }
        }
        if m.strips[i].sink.is_none() {
            continue;
        }
        apply(&mut c, &m, Set::Vol(i, f[0]))?;
        if m.strips[i].mute != (f[1] > 0.5) {
            apply(&mut c, &m, Set::Mute(i))?;
        }
        for b in 0..2 {
            if let Some((index, _)) = m.strips[i].route[b] {
                c.ack(Command::SetSinkInputMute(p::SetStreamMuteParams {
                    index,
                    mute: f[2 + b] < 0.5,
                }))?;
            }
        }
    }
    Ok(())
}
