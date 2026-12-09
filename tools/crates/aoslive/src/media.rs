//! What is playing: every MPRIS player on the session bus (the SoundCloud
//! client, browsers, mpv...) and every AVRCP player BlueZ exports on the
//! system bus (a phone streaming to this PC). Loaded once, then kept
//! current from signals; position is interpolated, never polled.

use aosblue::dbus::{Arg, Bus, ERROR, Msg, RETURN, SIGNAL, Val};
use std::time::{Duration, Instant};

const MPRIS: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const MPATH: &str = "/org/mpris/MediaPlayer2";
const BLUEZ: &str = "org.bluez";
const AVRCP: &str = "org.bluez.MediaPlayer1";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const DBUS: &str = "org.freedesktop.DBus";

/// A paused player stays on screen this long, so it can be resumed.
pub const HOLD: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Src {
    Mpris,
    Bt,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub src: Src,
    /// MPRIS: the player's unique bus name. BlueZ: the player object path.
    pub id: String,
    /// "SoundCloud", "Brave", or the phone's name.
    pub source: String,
    pub title: String,
    pub artist: String,
    /// `mpris:artUrl`, empty when the player sends none.
    pub art: String,
    pub playing: bool,
    /// Track length and position at `at`, in microseconds.
    pub len: u64,
    pub pos: u64,
    pub at: Instant,
    /// Last play/pause change.
    pub since: Instant,
    /// The aosmusic (YouTube Music) browser: control it through its socket.
    pub music: bool,
}

impl Player {
    fn new(src: Src, id: &str, source: String) -> Self {
        let now = Instant::now();
        Player {
            src,
            id: id.into(),
            source,
            title: String::new(),
            artist: String::new(),
            art: String::new(),
            playing: false,
            len: 0,
            pos: 0,
            at: now,
            since: now,
            music: false,
        }
    }

    pub fn position(&self, now: Instant) -> u64 {
        let p = self.pos
            + if self.playing {
                now.saturating_duration_since(self.at).as_micros() as u64
            } else {
                0
            };
        if self.len > 0 { p.min(self.len) } else { p }
    }

    pub fn shown(&self, now: Instant) -> bool {
        self.playing || (!self.title.is_empty() && now.saturating_duration_since(self.since) < HOLD)
    }

    fn set_playing(&mut self, on: bool) {
        if on != self.playing {
            self.pos = self.position(Instant::now());
            self.at = Instant::now();
            self.playing = on;
            self.since = Instant::now();
        }
    }

    fn set_pos(&mut self, us: u64) {
        self.pos = us;
        self.at = Instant::now();
    }

    /// MPRIS `Player` properties.
    fn mpris(&mut self, props: &Val) {
        // Metadata first: a new track resets the position, which a Position
        // in the same update then sets.
        for (k, v) in props
            .dict()
            .filter(|p| p.0 == "Metadata")
            .chain(props.dict().filter(|p| p.0 != "Metadata"))
        {
            match k {
                "PlaybackStatus" => self.set_playing(v.str() == Some("Playing")),
                "Position" => self.set_pos(v.int().unwrap_or(0).max(0) as u64),
                "Metadata" => {
                    let (mut title, mut artist, mut len) = (String::new(), String::new(), 0);
                    self.art.clear();
                    for (k, v) in v.get().dict() {
                        match k {
                            "xesam:title" => title = v.str().unwrap_or("").into(),
                            "xesam:artist" => {
                                artist = v
                                    .get()
                                    .arr()
                                    .iter()
                                    .filter_map(Val::str)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            }
                            "mpris:length" => len = v.int().unwrap_or(0).max(0) as u64,
                            "mpris:artUrl" => self.art = v.str().unwrap_or("").into(),
                            _ => {}
                        }
                    }
                    if title != self.title {
                        self.set_pos(0);
                    }
                    (self.title, self.artist, self.len) = (title, artist, len);
                }
                _ => {}
            }
        }
    }

    /// BlueZ `MediaPlayer1` properties (milliseconds).
    fn avrcp(&mut self, props: &Val) {
        for (k, v) in props
            .dict()
            .filter(|p| p.0 == "Track")
            .chain(props.dict().filter(|p| p.0 != "Track"))
        {
            match k {
                "Status" => self.set_playing(v.str() == Some("playing")),
                "Position" => self.set_pos(v.int().unwrap_or(0) as u64 * 1000),
                "Track" => {
                    let mut title = String::new();
                    for (k, v) in v.get().dict() {
                        match k {
                            "Title" => title = v.str().unwrap_or("").into(),
                            "Artist" => self.artist = v.str().unwrap_or("").into(),
                            "Duration" => self.len = v.int().unwrap_or(0) as u64 * 1000,
                            _ => {}
                        }
                    }
                    if title != self.title {
                        self.title = title;
                        self.set_pos(0);
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Cmd {
    Prev,
    Toggle,
    Next,
}

/// A call whose reply we still wait for.
enum Wait {
    Names,
    /// `GetAll` on a player: its well-known name.
    All(String),
    Identity(String),
    Position(String),
    /// The process behind a player's unique name.
    Pid(String),
    Objects,
}

#[derive(Default)]
pub struct Media {
    pub players: Vec<Player>,
    /// BlueZ device path -> its name, for the source label.
    devices: Vec<(String, String)>,
    /// MPRIS well-known name -> "SoundCloud", from `Identity`.
    idents: Vec<(String, String)>,
    wait: Vec<(Src, u32, Wait)>,
}

impl Media {
    /// Subscribe and ask for the current state; replies come through `handle`.
    pub fn start_session(&mut self, bus: &mut Bus) -> std::io::Result<()> {
        bus.watch(&format!(
            "type='signal',sender='{DBUS}',member='NameOwnerChanged',arg0namespace='{MPRIS}'"
        ))?;
        bus.watch(&format!("type='signal',path='{MPATH}'"))?;
        let s = bus.call(DBUS, "/org/freedesktop/DBus", DBUS, "ListNames", &[])?;
        self.wait.push((Src::Mpris, s, Wait::Names));
        Ok(())
    }

    pub fn start_system(&mut self, bus: &mut Bus) -> std::io::Result<()> {
        bus.watch(&format!("type='signal',sender='{BLUEZ}'"))?;
        bus.watch(&format!(
            "type='signal',sender='{DBUS}',member='NameOwnerChanged',arg0='{BLUEZ}'"
        ))?;
        self.load_bluez(bus)
    }

    fn load_bluez(&mut self, bus: &mut Bus) -> std::io::Result<()> {
        let om = "org.freedesktop.DBus.ObjectManager";
        let s = bus.call(BLUEZ, "/", om, "GetManagedObjects", &[])?;
        self.wait.push((Src::Bt, s, Wait::Objects));
        Ok(())
    }

    fn add_mpris(&mut self, bus: &mut Bus, name: &str) {
        let all = bus.call(name, MPATH, PROPS, "GetAll", &[Arg::Str(PLAYER)]);
        let id = bus.call(
            name,
            MPATH,
            PROPS,
            "Get",
            &[Arg::Str(MPRIS), Arg::Str("Identity")],
        );
        if let (Ok(a), Ok(i)) = (all, id) {
            self.wait.push((Src::Mpris, a, Wait::All(name.into())));
            self.wait.push((Src::Mpris, i, Wait::Identity(name.into())));
        }
    }

    fn player(&mut self, src: Src, id: &str) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.src == src && p.id == id)
    }

    fn bt_player(&mut self, path: &str, props: &Val) {
        // /org/bluez/hci0/dev_XX/avrcp/player0 -> /org/bluez/hci0/dev_XX
        let dev = path.split('/').take(5).collect::<Vec<_>>().join("/");
        let name = self
            .devices
            .iter()
            .find(|d| d.0 == dev)
            .map_or("Bluetooth", |d| d.1.as_str())
            .to_owned();
        if self.player(Src::Bt, path).is_none() {
            self.players.push(Player::new(Src::Bt, path, name));
        }
        self.player(Src::Bt, path).unwrap().avrcp(props);
    }

    /// Apply one message from either bus. True when anything visible changed.
    pub fn handle(&mut self, src: Src, bus: &mut Bus, m: &Msg) -> bool {
        match m.kind {
            RETURN | ERROR => {
                let Some(i) = self.wait.iter().position(|w| w.0 == src && w.1 == m.reply) else {
                    return false;
                };
                let w = self.wait.remove(i).2;
                if m.kind == ERROR {
                    return false;
                }
                self.reply(bus, w, m)
            }
            SIGNAL => self.signal(src, bus, m),
            _ => false,
        }
    }

    fn reply(&mut self, bus: &mut Bus, w: Wait, m: &Msg) -> bool {
        match w {
            Wait::Names => {
                for n in m.arg(0).arr().iter().filter_map(Val::str) {
                    if n.starts_with("org.mpris.MediaPlayer2.") {
                        self.add_mpris(bus, n);
                    }
                }
                false
            }
            Wait::All(name) => {
                // A reply comes from the player's unique name, which is what
                // its signals carry.
                let label = self
                    .idents
                    .iter()
                    .find(|i| i.0 == name)
                    .map_or_else(|| fallback(&name), |i| i.1.clone());
                if self.player(Src::Mpris, &m.sender).is_none() {
                    self.players.push(Player::new(Src::Mpris, &m.sender, label));
                    let pid = Arg::Str(&m.sender);
                    let path = "/org/freedesktop/DBus";
                    if let Ok(s) = bus.call(DBUS, path, DBUS, "GetConnectionUnixProcessID", &[pid])
                    {
                        self.wait.push((Src::Mpris, s, Wait::Pid(m.sender.clone())));
                    }
                }
                self.player(Src::Mpris, &m.sender).unwrap().mpris(m.arg(0));
                true
            }
            Wait::Identity(name) => {
                let id = m.arg(0).str().unwrap_or("").to_owned();
                if let Some(p) = self.player(Src::Mpris, &m.sender)
                    && !p.music
                {
                    p.source.clone_from(&id);
                }
                self.idents.push((name, id));
                true
            }
            Wait::Position(id) => {
                let us = m.arg(0).int().unwrap_or(0).max(0) as u64;
                self.player(Src::Mpris, &id)
                    .map(|p| p.set_pos(us))
                    .is_some()
            }
            Wait::Pid(id) => {
                // aosmusic's Brave runs with its own profile; its MPRIS name
                // looks like any other Brave's, so tell it by command line.
                let cmd = std::fs::read(format!("/proc/{}/cmdline", m.arg(0).int().unwrap_or(0)));
                let music = cmd.is_ok_and(|c| {
                    c.split(|&b| b == 0).any(|a| {
                        a.starts_with(b"--user-data-dir=") && a.ends_with(b"/.local/share/aosmusic")
                    })
                });
                match self.player(Src::Mpris, &id) {
                    Some(p) if music => {
                        p.music = true;
                        p.source = "YouTube Music".into();
                        true
                    }
                    _ => false,
                }
            }
            Wait::Objects => {
                self.players.retain(|p| p.src != Src::Bt);
                for obj in m.arg(0).arr() {
                    let [path, ifaces] = obj.arr() else { continue };
                    let path = path.str().unwrap_or("");
                    for (iface, props) in ifaces.dict() {
                        self.bluez_iface(path, iface, props);
                    }
                }
                true
            }
        }
    }

    fn bluez_iface(&mut self, path: &str, iface: &str, props: &Val) {
        match iface {
            "org.bluez.Device1" => {
                let name = props
                    .dict()
                    .find(|p| p.0 == "Alias")
                    .and_then(|p| p.1.str())
                    .unwrap_or("Bluetooth");
                self.devices.retain(|d| d.0 != path);
                self.devices.push((path.into(), name.into()));
                for p in &mut self.players {
                    if p.src == Src::Bt && p.id.starts_with(path) {
                        p.source = name.into();
                    }
                }
            }
            AVRCP => self.bt_player(path, props),
            _ => {}
        }
    }

    fn signal(&mut self, src: Src, bus: &mut Bus, m: &Msg) -> bool {
        match (src, m.member.as_str()) {
            (Src::Mpris, "NameOwnerChanged") => {
                let [name, old, new] = [0, 1, 2].map(|i| m.arg(i).str().unwrap_or(""));
                let gone = !old.is_empty() && {
                    let n = self.players.len();
                    self.players
                        .retain(|p| !(p.src == Src::Mpris && p.id == old));
                    n != self.players.len()
                };
                if !new.is_empty() {
                    self.idents.retain(|i| i.0 != name);
                    self.add_mpris(bus, name);
                }
                gone
            }
            (Src::Bt, "NameOwnerChanged") => {
                // bluetoothd restarted or stopped.
                self.players.retain(|p| p.src != Src::Bt);
                if !m.arg(2).str().unwrap_or("").is_empty() {
                    let _ = self.load_bluez(bus);
                }
                true
            }
            (Src::Mpris, "PropertiesChanged") if m.arg(0).str() == Some(PLAYER) => {
                let Some(p) = self.player(Src::Mpris, &m.sender) else {
                    return false;
                };
                let was = p.playing;
                p.mpris(m.arg(1));
                if p.playing != was
                    && let Ok(s) = bus.call(
                        &m.sender,
                        MPATH,
                        PROPS,
                        "Get",
                        &[Arg::Str(PLAYER), Arg::Str("Position")],
                    )
                {
                    self.wait
                        .push((Src::Mpris, s, Wait::Position(m.sender.clone())));
                }
                true
            }
            (Src::Mpris, "Seeked") => {
                let us = m.arg(0).int().unwrap_or(0).max(0) as u64;
                self.player(Src::Mpris, &m.sender)
                    .map(|p| p.set_pos(us))
                    .is_some()
            }
            (Src::Bt, "PropertiesChanged") => {
                let iface = m.arg(0).str().unwrap_or("");
                if iface == AVRCP && self.player(Src::Bt, &m.path).is_some() {
                    self.player(Src::Bt, &m.path).unwrap().avrcp(m.arg(1));
                    true
                } else if iface == "org.bluez.Device1" && m.arg(1).dict().any(|p| p.0 == "Alias") {
                    self.bluez_iface(&m.path.clone(), iface, m.arg(1));
                    true
                } else {
                    false
                }
            }
            (Src::Bt, "InterfacesAdded") => {
                let path = m.arg(0).str().unwrap_or("").to_owned();
                for (iface, props) in m.arg(1).dict() {
                    self.bluez_iface(&path, iface, props);
                }
                true
            }
            (Src::Bt, "InterfacesRemoved") => {
                let path = m.arg(0).str().unwrap_or("");
                if m.arg(1).arr().iter().any(|i| i.str() == Some(AVRCP)) {
                    self.players.retain(|p| !(p.src == Src::Bt && p.id == path));
                }
                if m.arg(1)
                    .arr()
                    .iter()
                    .any(|i| i.str() == Some("org.bluez.Device1"))
                {
                    self.devices.retain(|d| d.0 != path);
                }
                true
            }
            _ => false,
        }
    }

    /// Every reply we asked for has arrived.
    pub fn settled(&self) -> bool {
        self.wait.is_empty()
    }

    /// What to show, most relevant first: playing, then the latest paused.
    pub fn shown(&self, now: Instant) -> Vec<&Player> {
        // Order of arrival, so a card never jumps under the pointer.
        self.players
            .iter()
            .filter(|p| p.shown(now))
            .take(3)
            .collect()
    }

    /// The player the media keys drive: the latest to start playing.
    pub fn top(&self, now: Instant) -> Option<&Player> {
        let shown = self.shown(now);
        let latest = |p: &&&Player| p.since;
        (shown.iter().filter(|p| p.playing).max_by_key(latest))
            .or(shown.iter().max_by_key(latest))
            .copied()
            .or(self.players.first())
    }

    /// When the screen next needs a redraw on its own: the next second of a
    /// playing track, or a paused card leaving.
    pub fn deadline(&self, now: Instant) -> Option<Duration> {
        // Ticks land on whole seconds of the track, so other wakeups never
        // push the clock back.
        self.shown(now)
            .iter()
            .filter_map(|p| {
                let at = p.position(now);
                if !p.playing {
                    Some((p.since + HOLD).saturating_duration_since(now))
                } else if p.len > 0 && at < p.len {
                    Some(Duration::from_micros(1_000_000 - at % 1_000_000))
                } else {
                    None // no clock to advance
                }
            })
            .min()
    }

    pub fn command(&self, mpris: Option<&mut Bus>, bt: Option<&mut Bus>, p: &Player, c: Cmd) {
        let (bus, iface, dest) = match p.src {
            Src::Mpris => (mpris, PLAYER, p.id.as_str()),
            Src::Bt => (bt, AVRCP, BLUEZ),
        };
        let path = if p.src == Src::Mpris { MPATH } else { &p.id };
        let member = match (c, p.src, p.playing) {
            (Cmd::Prev, ..) => "Previous",
            (Cmd::Next, ..) => "Next",
            (Cmd::Toggle, Src::Mpris, _) => "PlayPause",
            (Cmd::Toggle, Src::Bt, true) => "Pause",
            (Cmd::Toggle, Src::Bt, false) => "Play",
        };
        if p.music && music(c).is_ok() {
            return;
        }
        if let Some(b) = bus {
            let _ = b.call(dest, path, iface, member, &[]);
        }
    }
}

/// One command to aosmusic's socket. Its browser is running (it owns this
/// player), so this never starts the daemon from cold.
fn music(c: Cmd) -> std::io::Result<()> {
    use std::io::Write;
    let dir = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    let mut s =
        std::os::unix::net::UnixStream::connect(std::path::Path::new(&dir).join("aosmusic.sock"))?;
    s.write_all(match c {
        Cmd::Prev => b"prev\n",
        Cmd::Toggle => b"toggle\n",
        Cmd::Next => b"next\n",
    })
}

/// "org.mpris.MediaPlayer2.chromium.instance42" -> "chromium"
fn fallback(name: &str) -> String {
    let n = name.trim_start_matches("org.mpris.MediaPlayer2.");
    n.split(".instance").next().unwrap_or(n).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(v: Val) -> Val {
        Val::Var(Box::new(v))
    }
    fn s(v: &str) -> Val {
        Val::Str(v.into())
    }
    fn dict(kv: Vec<(&str, Val)>) -> Val {
        Val::Arr(
            kv.into_iter()
                .map(|(k, v)| Val::Tup(vec![s(k), var(v)]))
                .collect(),
        )
    }

    #[test]
    fn mpris_metadata() {
        let mut p = Player::new(Src::Mpris, ":1.4", "SoundCloud".into());
        p.mpris(&dict(vec![
            ("PlaybackStatus", s("Playing")),
            (
                "Metadata",
                dict(vec![
                    ("xesam:title", s("Windowlicker")),
                    ("xesam:artist", Val::Arr(vec![s("Aphex Twin")])),
                    ("mpris:length", Val::Int(370_000_000)),
                ]),
            ),
        ]));
        assert!(p.playing);
        assert_eq!(
            (p.title.as_str(), p.artist.as_str()),
            ("Windowlicker", "Aphex Twin")
        );
        assert_eq!(p.len, 370_000_000);
        p.mpris(&dict(vec![("PlaybackStatus", s("Paused"))]));
        assert!(!p.playing && p.shown(Instant::now()));
        assert!(!p.shown(Instant::now() + HOLD));
    }

    #[test]
    fn avrcp_track() {
        let mut p = Player::new(
            Src::Bt,
            "/org/bluez/hci0/dev_X/avrcp/player0",
            "iPad".into(),
        );
        p.avrcp(&dict(vec![
            ("Status", s("playing")),
            ("Position", Val::UInt(61_000)),
            (
                "Track",
                dict(vec![
                    ("Title", s("Song")),
                    ("Artist", s("Band")),
                    ("Duration", Val::UInt(200_000)),
                ]),
            ),
        ]));
        assert!(p.playing);
        assert_eq!((p.title.as_str(), p.len), ("Song", 200_000_000));
        // The Position sent with a new track wins over the reset.
        assert!(p.position(Instant::now()) >= 61_000_000);
    }

    #[test]
    fn names() {
        assert_eq!(
            fallback("org.mpris.MediaPlayer2.chromium.instance42"),
            "chromium"
        );
        assert_eq!(fallback("org.mpris.MediaPlayer2.aoscloud"), "aoscloud");
    }
}
