//! aosmusic: YouTube Music for Agent OS, without a browser.
//!
//! YouTube Music's own web API (InnerTube, src/yt.rs, through curl) answers
//! search, feeds, lists, radio and lyrics; yt-dlp only finds a song's audio
//! stream, and mpv plays it (audio only, ~75 MB). aosmusic keeps the queue, resolves the next song while the current one
//! plays (YouTube holds a fresh stream back a few seconds), and serves a Unix
//! socket: one text command per line in, JSON lines out. The companion tab
//! (aospad), the Super+Y picker and the CLI are clients. mpv-mpris publishes
//! MPRIS as "YouTube Music" with title, artist, album and art.
//!
//! On demand: systemd starts `aosmusic serve` on the first connection; mpv
//! starts on the first song, quits after ten minutes without music or
//! watchers, and the daemon exits soon after.
//!
//! Signed in (`aosmusic login`: Google's own sign-in page in a throwaway
//! Brave window), the home feed, library, history, likes and radio are the
//! account's. Signed out, the feed is
//! YouTube Music's generic one and likes are kept on this machine.

mod json;
mod yt;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use json::{J, q};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// Nothing playing and nobody watching this long: quit mpv.
const IDLE: Duration = Duration::from_secs(600);
/// mpv gone and no clients: exit.
const LINGER: Duration = Duration::from_secs(30);
/// Stream URLs expire after ~6 h; re-resolve well before.
const FRESH: Duration = Duration::from_secs(3 * 3600);
/// The home feed is fetched again after this long.
const STALE: Duration = Duration::from_secs(600);
/// Google's sign-in page, which hands over to YouTube Music.
const LOGIN: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";

const USAGE: &str = "usage: aosmusic <command>
  toggle | play | pause | next | prev | like | dislike   the player (dislike: skip it, never again)
  seek <seconds> | vol <0-100> | up <n>                position, volume, n-th song in Up next
  play <video id> [LM|open]                            play a song (LM: through your likes, open: the opened list)
  add <video id> | drop <n> | shuffle | clear          Up next: play next, remove the n-th, shuffle, empty
  search <words> | home | explore | likes | library | history    print results as JSON
  open <album, playlist or artist id>                  its songs as JSON
  lyrics                                               the playing song's lyrics as JSON (synced when found)
  login | logout                                       sign in to your YouTube Music account, or out
  state                                                print the player as JSON
  pick                                                 search and play from a menu (wofi)
  quit                                                 stop and close the player";

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        Some("serve") => serve(),
        Some("pick") => pick(),
        Some("login") => login(),
        None | Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(_) => cli(&a.join(" ")).map(|o| o.into_iter().for_each(|o| println!("{o}"))),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aosmusic: {e}");
            ExitCode::FAILURE
        }
    }
}

fn env_path(k: &str, or: impl FnOnce() -> PathBuf) -> PathBuf {
    std::env::var_os(k).map_or_else(or, PathBuf::from)
}
fn runtime() -> PathBuf {
    env_path("XDG_RUNTIME_DIR", std::env::temp_dir)
}
fn sock() -> PathBuf {
    runtime().join("aosmusic.sock")
}
/// mpv's socket and the album art files; removed when the daemon exits.
fn scratch() -> PathBuf {
    runtime().join("aosmusic")
}
fn data() -> PathBuf {
    env_path("HOME", PathBuf::new).join(".local/share/aosmusic")
}
fn likes_file() -> PathBuf {
    data().join("likes")
}
/// Songs disliked here, one id per line: radio leaves them out.
fn disliked_file() -> PathBuf {
    data().join("disliked")
}
/// The account's YouTube cookies (Netscape format, for curl).
fn jar() -> PathBuf {
    data().join("cookies")
}
fn now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

// ---- client side ----------------------------------------------------------

/// Send one command; for the ones that answer, wait for and return the answer.
fn cli(line: &str) -> io::Result<Option<String>> {
    let mut s = UnixStream::connect(sock())?;
    s.write_all(format!("{line}\n").as_bytes())?;
    let want = match line.split(' ').next() {
        Some("state") => "{\"state\"",
        Some("search" | "likes" | "home" | "explore" | "library" | "history" | "open") => {
            "{\"list\""
        }
        Some("lyrics") => "{\"lyrics\"",
        _ => return Ok(None),
    };
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let (mut buf, mut b) = (Vec::new(), [0; 65536]);
    loop {
        let n = s.read(&mut b)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&b[..n]);
        while let Some(i) = buf.iter().position(|&c| c == b'\n') {
            let l: Vec<u8> = buf.drain(..=i).collect();
            let l = String::from_utf8_lossy(&l[..i]).into_owned();
            if l.starts_with(want) || l.starts_with("{\"err\"") {
                return Ok(Some(l));
            }
        }
    }
}

/// A menu of wofi's: the chosen line, or None when dismissed.
fn wofi(prompt: &str, lines: &str) -> io::Result<Option<String>> {
    let mut c = Command::new("wofi")
        .args(["--dmenu", "--insensitive", "--prompt", prompt])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    c.stdin.take().map(|mut i| i.write_all(lines.as_bytes()));
    let o = String::from_utf8_lossy(&c.wait_with_output()?.stdout)
        .trim()
        .to_owned();
    Ok((!o.is_empty()).then_some(o))
}

/// A wofi menu of items: the command for the one chosen, or what was typed.
fn choose(prompt: &str, items: &[&J]) -> io::Result<Option<Result<String, String>>> {
    let line = |t: &J| match t.get("by").str() {
        "" => t.get("title").str().to_owned(),
        by => format!("{}  ·  {by}", t.get("title").str()),
    };
    let menu: String = items.iter().map(|t| line(t) + "\n").collect();
    Ok(
        wofi(prompt, &menu)?.map(|c| match items.iter().find(|t| line(t) == c) {
            Some(t) if t.get("open").str().is_empty() => Ok(format!("play {}", t.get("id").str())),
            Some(t) => Ok(format!("open {}", t.get("open").str())),
            None => Err(c),
        }),
    )
}

/// Super+Y: your home feed; type to search instead. Albums and playlists open.
fn pick() -> io::Result<()> {
    let ask = |c: &str| J::parse(&cli(c).ok().flatten().unwrap_or_default()).unwrap_or_default();
    let home = ask("home");
    let feed: Vec<&J> = home
        .get("shelves")
        .arr()
        .iter()
        .flat_map(|s| s.get("items").arr())
        .collect();
    let mut pick = choose("YouTube Music", &feed)?;
    if let Some(Err(words)) = &pick {
        let r = ask(&format!("search {words}"));
        pick = choose(words, &r.get("items").arr().iter().collect::<Vec<_>>())?;
    }
    match pick {
        Some(Ok(c)) if c.starts_with("open ") => {
            let r = ask(&c);
            if let Some(Ok(p)) = choose(
                r.get("title").str(),
                &r.get("items").arr().iter().collect::<Vec<_>>(),
            )? {
                cli(&format!("{p} open"))?;
            }
        }
        Some(Ok(c)) => drop(cli(&c)?),
        _ => {}
    }
    Ok(())
}

/// Wayland when there is one: a systemd unit lacks XDG_SESSION_TYPE, so
/// Brave's own guess would be XWayland. (macOS has no such choice.)
fn ozone() -> &'static str {
    if cfg!(target_os = "macos") {
        "--no-default-browser-check"
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "--ozone-platform=wayland"
    } else {
        "--ozone-platform-hint=auto"
    }
}

/// The Chromium the sign-in runs in: Brave Origin on Agent OS; on macOS the
/// first of Brave, Chrome or Edge that is installed.
fn browser() -> &'static str {
    if cfg!(not(target_os = "macos")) {
        return "brave-origin";
    }
    [
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists())
    .unwrap_or("Brave Browser")
}

/// Sign in on Google's own page, in a plain Brave window with a throwaway
/// profile (Google refuses sign-in in a browser driven over DevTools). Once
/// you close it, the profile is opened again headless, read over the
/// DevTools pipe (fds 3 and 4) for its youtube.com cookies (only those),
/// which go to `jar()`, readable by you alone; then the profile is removed.
fn login() -> io::Result<()> {
    let dir = runtime().join("aosmusic-login");
    let _ = std::fs::remove_dir_all(&dir);
    let brave = std::env::var("AOSMUSIC_BROWSER").unwrap_or_else(|_| browser().into());
    // A fixed cookie key, the same for both runs: the profile never leaves $XDG_RUNTIME_DIR.
    let common = [
        format!("--user-data-dir={}", dir.display()),
        "--password-store=basic".into(),
        "--no-first-run".into(),
    ];
    Command::new(&brave)
        .args(&common)
        .args([
            "--no-default-browser-check",
            ozone(),
            &format!("--app={LOGIN}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    let mut kid = Command::new("sh")
        .arg("-c")
        .arg(r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#)
        .arg(&brave)
        .args(&common)
        .args(["--headless=new", "--remote-debugging-pipe", "about:blank"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(mut tx), Some(mut rx)) = (kid.stdin.take(), kid.stdout.take()) else {
        return Err(io::Error::other("no DevTools pipe"));
    };
    let _ = tx.write_all(b"{\"id\":1,\"method\":\"Storage.getCookies\"}\0");
    let (mut buf, mut b) = (Vec::new(), [0; 65536]);
    let reply = loop {
        if let Some(i) = buf.iter().position(|&c| c == 0) {
            let m: Vec<u8> = buf.drain(..=i).collect();
            if m.starts_with(b"{\"id\":1,") {
                break J::parse(&String::from_utf8_lossy(&m[..i])).unwrap_or_default();
            }
            continue;
        }
        match rx.read(&mut b) {
            Ok(n @ 1..) => buf.extend_from_slice(&b[..n]),
            _ => break J::Null,
        }
    };
    let _ = tx.write_all(b"{\"id\":2,\"method\":\"Browser.close\"}\0");
    drop(tx);
    let _ = kid.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let cookies = reply.get("result").get("cookies").arr();
    let yt: Vec<&J> = cookies
        .iter()
        .filter(|c| c.get("domain").str().ends_with("youtube.com"))
        .collect();
    if !yt.iter().any(|c| c.get("name").str() == "SAPISID") {
        return Err(io::Error::other("not signed in"));
    }
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let mut f = "# Netscape HTTP Cookie File\n".to_owned();
    for c in yt {
        let d = c.get("domain").str();
        f += &format!(
            "{d}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            tf(d.starts_with('.')),
            c.get("path").str(),
            tf(c.get("secure").truthy()),
            c.get("expires").num().unwrap_or(0.0).max(0.0) as u64,
            c.get("name").str(),
            c.get("value").str()
        );
    }
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(data())?;
    let _ = std::fs::remove_file(jar());
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(jar())?
        .write_all(f.as_bytes())?;
    println!("Signed in to YouTube Music.");
    // The daemon picks the account up now.
    cli("account").map(drop)
}

// ---- the daemon -----------------------------------------------------------

fn listener() -> io::Result<UnixListener> {
    if std::env::var("LISTEN_FDS").as_deref() == Ok("1") {
        use std::os::fd::FromRawFd;
        // SAFETY: with LISTEN_FDS=1 systemd hands us exactly one listening
        // socket as fd 3 (sd_listen_fds(3)), and nothing else owns it.
        #[allow(unsafe_code)]
        return Ok(unsafe { UnixListener::from_raw_fd(3) });
    }
    let p = sock();
    if UnixStream::connect(&p).is_ok() {
        return Err(io::Error::other("already running"));
    }
    let _ = std::fs::remove_file(&p);
    UnixListener::bind(p)
}

struct Client {
    s: UnixStream,
    buf: Vec<u8>,
    watch: bool,
}

use yt::Item as Track;

/// A playable stream, from yt-dlp.
struct Stream {
    url: String,
    agent: String,
    /// YouTube holds a new stream back until this time (unix seconds).
    at: f64,
    title: String,
    by: String,
    album: String,
    /// Square album art (Google's image host) or the video thumbnail.
    art: String,
    got: Instant,
}

/// Where a list read page by page goes.
#[derive(Clone, Copy)]
enum To {
    /// An album, playlist or artist's songs, for a client.
    Open(usize),
    /// The account's liked songs, for a client if one asked.
    Likes(Option<usize>),
}

/// A yt-dlp, curl or login run whose output we're waiting for.
enum Job {
    /// A song's stream (yt-dlp: the only thing it still does).
    Resolve(String),
    /// Search number `seq`: all kinds (top result, albums, artists) or songs only.
    Search {
        who: usize,
        seq: u32,
        songs: bool,
    },
    /// Radio after a song: YouTube Music's "Up next" mix for it, or its next page.
    Radio,
    /// Page n of a list, continuing with the first page's visitorData.
    Page {
        to: To,
        n: usize,
        visitor: String,
    },
    /// Feed f (HOME or EXPLORE), page n (more shelves follow on later pages).
    Feed(usize, usize),
    /// An artist's page, for its songs' playlist, for a client.
    Artist(usize),
    Library(usize),
    History(usize),
    /// Lyrics for a song: LRCLIB's synced ones, YouTube Music's lyrics tab, its text.
    Lrc(String),
    LyrTab(String),
    LyrText(String),
    Login,
    /// Nothing to read: album art, a like sent to the account.
    Quiet,
}

struct Proc {
    job: Job,
    kid: Child,
    out: ChildStdout,
    buf: Vec<u8>,
}

/// A feed of shelves (Home, Explore), when fetched, and who waits for it.
#[derive(Default)]
struct Feed {
    shelves: Vec<String>,
    /// Shelves of a feed still coming in, and its visitorData.
    new: Vec<String>,
    visitor: String,
    at: Option<Instant>,
    wait: Vec<usize>,
}
const HOME: usize = 0;
const EXPLORE: usize = 1;
const FEEDS: [&str; 2] = ["home", "explore"];

/// The lyrics being looked up: LRCLIB's (synced, plain) and YouTube Music's text.
#[derive(Default)]
struct Lyr {
    id: String,
    who: Vec<usize>,
    lrc: Option<(String, String)>,
    yt: Option<String>,
}

/// `next`'s settings for an audio-only, endless mix.
const MIX: &str = r#""enablePersistentPlaylistPanel":true,"isAudioOnly":true,"tunerSettingValue":"AUTOMIX_SETTING_NORMAL""#;
/// Search's "Songs" filter.
const SONGS: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";

fn spawn(job: Job, cmd: &str, args: &[&str]) -> io::Result<Proc> {
    let mut kid = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let out = kid
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("no stdout"))?;
    Ok(Proc {
        job,
        kid,
        out,
        buf: Vec::new(),
    })
}

/// An InnerTube call (yt.rs) through curl.
fn api(job: Job, endpoint: &str, body: &str, visitor: &str) -> io::Result<Proc> {
    let a = yt::call(endpoint, body, &jar(), visitor);
    spawn(
        job,
        "curl",
        &a.iter().map(String::as_str).collect::<Vec<_>>(),
    )
}

/// The browse id of an album, playlist or artist id: playlists take "VL".
fn browse_id(id: &str) -> String {
    if ["VL", "MPRE", "UC", "FE"].iter().any(|p| id.starts_with(p)) {
        id.into()
    } else {
        format!("VL{id}")
    }
}

/// "3:21" or "1:02:03" in seconds.
fn secs(c: &str) -> f64 {
    c.split(':')
        .fold(0.0, |a, p| a * 60.0 + p.parse::<f64>().unwrap_or(0.0))
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

fn video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn clock(s: f64) -> String {
    let s = s as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// mpv over its JSON IPC socket.
struct Mpv {
    kid: Child,
    s: UnixStream,
    buf: Vec<u8>,
}

impl Mpv {
    fn start(vol: f64) -> io::Result<Mpv> {
        let ipc = scratch().join("mpv.sock");
        let _ = std::fs::remove_file(&ipc);
        let kid = Command::new("mpv")
            .args([
                "--idle=yes",
                "--no-video",
                "--no-terminal",
                "--no-config",
                "--ytdl=no",
                // The name in MPRIS (Identity) and in the mixer's Now playing.
                "--audio-client-name=YouTube Music",
            ])
            // --no-config skips /etc/mpv/scripts, so load MPRIS by hand (Linux;
            // the macOS app publishes Now Playing itself).
            .args(cfg!(target_os = "linux").then_some("--script=/usr/lib/mpv-mpris/mpris.so"))
            .arg(format!("--volume={vol}"))
            .arg(format!("--input-ipc-server={}", ipc.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        for _ in 0..150 {
            if let Ok(s) = UnixStream::connect(&ipc) {
                s.set_nonblocking(true)?;
                let mut m = Mpv {
                    kid,
                    s,
                    buf: Vec::new(),
                };
                for (i, p) in ["pause", "volume", "time-pos", "duration"]
                    .iter()
                    .enumerate()
                {
                    m.cmd(&format!("[\"observe_property\",{},\"{p}\"]", i + 1));
                }
                return Ok(m);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(io::Error::other("mpv didn't start"))
    }
    fn cmd(&mut self, c: &str) {
        let _ = self
            .s
            .write_all(format!("{{\"command\":{c}}}\n").as_bytes());
    }
    fn set(&mut self, p: &str, v: &str) {
        self.cmd(&format!("[\"set_property\",\"{p}\",{v}]"));
    }
    /// Complete messages from mpv. Err: mpv is gone.
    fn read(&mut self) -> io::Result<Vec<J>> {
        let mut b = [0; 16384];
        loop {
            match self.s.read(&mut b) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        let mut out = Vec::new();
        while let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
            let m: Vec<u8> = self.buf.drain(..=i).collect();
            out.extend(J::parse(&String::from_utf8_lossy(&m[..i])));
        }
        Ok(out)
    }
}

struct Daemon {
    cl: Vec<Option<Client>>,
    mpv: Option<Mpv>,
    procs: Vec<Proc>,
    queue: Vec<Track>,
    at: usize,
    /// The song mpv has loaded, and the one waiting for its stream.
    loaded: Option<String>,
    want: Option<String>,
    /// Where to start `want` (a resume after an expired stream).
    from: f64,
    /// mpv has opened `loaded`; until then its position events are stale.
    ready: bool,
    streams: HashMap<String, Stream>,
    /// The song the radio started from ("LM", "open": a list), and the
    /// token for the radio's next page.
    radio_for: String,
    radio_more: Option<String>,
    /// Every song listed so far, for its title when it is played or queued.
    known: HashMap<String, Track>,
    /// The latest search, and its first half while the other is out.
    search_seq: u32,
    search_half: Option<(bool, Vec<Track>)>,
    likes: Vec<Track>,
    /// The album or playlist last opened, and the one coming in page by page.
    open: Vec<Track>,
    open_new: Vec<Track>,
    open_title: String,
    likes_new: Vec<Track>,
    /// Songs disliked here: never queued again.
    disliked: std::collections::HashSet<String>,
    /// Signed in: `jar()` holds the account's cookies.
    account: bool,
    feeds: [Feed; 2],
    lyr: Lyr,
    lyrics: HashMap<String, String>,
    paused: bool,
    vol: f64,
    pos: f64,
    dur: f64,
    /// Re-resolved once after a load error; reset when playback starts.
    retried: bool,
    sent: String,
    active: Instant,
}

impl Daemon {
    fn tell(&mut self, who: usize, line: &str) {
        if let Some(c) = self.cl.get_mut(who).and_then(Option::as_mut)
            && c.s.write_all(format!("{line}\n").as_bytes()).is_err()
        {
            self.cl[who] = None;
        }
    }
    /// To every watcher, and `who` if it asked.
    fn shout(&mut self, line: &str, who: Option<usize>) {
        for i in 0..self.cl.len() {
            if who == Some(i) || self.cl[i].as_ref().is_some_and(|c| c.watch) {
                self.tell(i, line);
            }
        }
    }
    fn watchers(&self) -> bool {
        self.cl.iter().flatten().any(|c| c.watch)
    }
    fn err(&mut self, e: &str, who: Option<usize>) {
        self.shout(&format!("{{\"err\":{}}}", q(e)), who);
    }
    fn run(&mut self, p: io::Result<Proc>) {
        match p {
            Ok(p) => self.procs.push(p),
            Err(e) => self.err(&format!("can't run yt-dlp or curl: {e}"), None),
        }
    }

    fn state(&self) -> String {
        let Some(t) = self.queue.get(self.at) else {
            return format!("{{\"account\":{}}}", self.account);
        };
        let s = self.streams.get(&t.id);
        let or = |a: Option<&String>, b: &str| {
            a.filter(|a| !a.is_empty())
                .map_or(b, |a| a.as_str())
                .to_owned()
        };
        let next: Vec<String> = self
            .queue
            .iter()
            .skip(self.at + 1)
            .take(10)
            .map(Track::json)
            .collect();
        let liked = self.likes.iter().any(|l| l.id == t.id);
        let on = self.ready && self.loaded.as_deref() == Some(&t.id);
        format!(
            "{{\"id\":{},\"art\":{},\"title\":{},\"by\":{},\"pos\":{:.1},\"dur\":{:.1},\"playing\":{},\"loading\":{},\"vol\":{},\"liked\":{liked},\"account\":{},\"next\":[{}]}}",
            q(&t.id),
            q(&or(
                s.map(|s| &s.art),
                &format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", t.id)
            )),
            q(&or(s.map(|s| &s.title), &t.title)),
            q(&or(s.map(|s| &s.by), &t.by)),
            if on { self.pos } else { 0.0 },
            if on { self.dur } else { 0.0 },
            on && !self.paused,
            !on && self.loaded.is_some() || self.want.is_some(),
            self.vol.round(),
            self.account,
            next.join(",")
        )
    }

    /// Play queue[i]: now if its stream is ready, else once it is.
    fn start(&mut self, i: usize, from: f64) {
        let Some(id) = self.queue.get(i).map(|t| t.id.clone()) else {
            return;
        };
        self.at = i;
        self.from = from;
        self.want = Some(id.clone());
        self.resolve(&id);
        self.load();
        if self.want.is_some()
            && let Some(m) = &mut self.mpv
        {
            m.set("pause", "true"); // hush the old song while this one resolves
        }
        self.publish();
    }

    fn resolve(&mut self, id: &str) {
        if self
            .streams
            .get(id)
            .is_some_and(|s| s.got.elapsed() < FRESH)
            || self
                .procs
                .iter()
                .any(|p| matches!(&p.job, Job::Resolve(r) if r == id))
        {
            return;
        }
        let url = format!("https://www.youtube.com/watch?v={id}");
        let p = spawn(
            Job::Resolve(id.into()),
            "yt-dlp",
            &[
                "--no-warnings",
                "--quiet",
                "--ignore-config",
                "-f",
                "bestaudio[acodec=opus]/bestaudio",
                "--no-playlist",
                "--print",
                "%(url)s",
                "--print",
                "%(available_at|0)s",
                "--print",
                "%(http_headers.User-Agent)s",
                "--print",
                "%(title)s",
                "--print",
                "%(artists.0,artist,uploader)s",
                "--print",
                "%(album)s",
                "--print",
                "%(thumbnails)j",
                &url,
            ],
        );
        self.run(p);
    }

    /// Hand the wanted stream to mpv, if it's resolved and YouTube lets it go.
    fn load(&mut self) {
        let Some(id) = self.want.clone() else { return };
        let Some(s) = self.streams.get(&id).filter(|s| s.got.elapsed() < FRESH) else {
            return;
        };
        if s.at > now() {
            return; // tick() tries again
        }
        let len = |s: &str| format!("%{}%{s}", s.len());
        // EDL carries the tags mpv-mpris publishes (title, artist, album).
        let edl = format!(
            "edl://!no_chapters;!global_tags,title={},artist={},album={};{}",
            len(&s.title),
            len(&s.by),
            len(&s.album),
            len(&s.url)
        );
        let art = scratch().join(format!("{id}.jpg"));
        let opts = format!(
            "{{\"user-agent\":{},\"force-media-title\":{},\"cover-art-files\":{}}}",
            q(&s.agent),
            q(&s.title),
            q(&art.display().to_string())
        );
        if self.mpv.is_none() {
            match Mpv::start(self.vol) {
                Ok(m) => self.mpv = Some(m),
                Err(e) => {
                    self.want = None;
                    return self.err(&format!("can't start mpv: {e}"), None);
                }
            }
        }
        let Some(m) = self.mpv.as_mut() else { return };
        m.cmd(&format!("[\"loadfile\",{},\"replace\",-1,{opts}]", q(&edl)));
        m.set("pause", "false");
        self.loaded = Some(id);
        self.want = None;
        self.ready = false;
        (self.pos, self.dur) = (self.from, 0.0); // file-loaded seeks to `from`
        self.prefetch();
    }

    /// Resolve the next song now, so it starts at once; top up the radio.
    fn prefetch(&mut self) {
        if let Some(n) = self.queue.get(self.at + 1).map(|t| t.id.clone()) {
            self.resolve(&n);
        }
        if self.at + 3 < self.queue.len() || self.procs.iter().any(|p| matches!(p.job, Job::Radio))
        {
            return;
        }
        // The mix's next page, else a new mix from the song playing now.
        let body = match (self.radio_more.take(), self.queue.get(self.at)) {
            (Some(t), _) => format!("\"continuation\":{},{MIX}", q(&t)),
            (None, Some(t)) if self.radio_for != t.id => {
                self.radio_for = t.id.clone();
                format!(
                    "\"videoId\":{},\"playlistId\":{},{MIX}",
                    q(&t.id),
                    q(&format!("RDAMVM{}", t.id))
                )
            }
            _ => return,
        };
        let p = api(Job::Radio, "next", &body, "");
        self.run(p);
    }

    /// Page `n` of a list for `to`.
    fn page(&mut self, to: To, n: usize, body: &str, visitor: String) {
        let p = api(
            Job::Page {
                to,
                n,
                visitor: visitor.clone(),
            },
            "browse",
            body,
            &visitor,
        );
        self.run(p);
    }

    /// A feed (Home, Explore): from the cache while fresh, else fetched.
    fn feed(&mut self, f: usize, who: usize) {
        if self.feeds[f].at.is_some_and(|t| t.elapsed() < STALE) {
            let m = self.feed_msg(f);
            return self.tell(who, &m);
        }
        self.feeds[f].wait.push(who);
        if !self
            .procs
            .iter()
            .any(|p| matches!(p.job, Job::Feed(g, _) if g == f))
        {
            let id = ["FEmusic_home", "FEmusic_explore"][f];
            let p = api(
                Job::Feed(f, 0),
                "browse",
                &format!("\"browseId\":{}", q(id)),
                "",
            );
            self.run(p);
        }
    }
    fn feed_msg(&self, f: usize) -> String {
        format!(
            "{{\"list\":\"{}\",\"shelves\":[{}]}}",
            FEEDS[f],
            self.feeds[f].shelves.join(",")
        )
    }

    /// Answer whoever waits for the lyrics once both sources are in (or
    /// LRCLIB's synced ones, which win at once).
    fn lyr_done(&mut self) {
        let l = &self.lyr;
        let body = match (&l.lrc, &l.yt) {
            (Some((s, _)), _) if !s.is_empty() => format!("\"lines\":{s}"),
            (Some((_, p)), Some(y)) => format!("\"text\":{}", q(if y.is_empty() { p } else { y })),
            _ => return,
        };
        let m = format!("{{\"lyrics\":{{\"id\":{},{body}}}}}", q(&l.id));
        self.lyrics.insert(l.id.clone(), m.clone());
        for who in std::mem::take(&mut self.lyr.who) {
            self.tell(who, &m);
        }
    }

    /// Songs listed: remembered for when they're played or queued.
    fn learn(&mut self, l: &[Track]) {
        for t in l.iter().filter(|t| !t.id.is_empty()) {
            self.known.entry(t.id.clone()).or_insert_with(|| t.clone());
        }
    }
    fn list(&self, name: &str, l: &[Track]) -> String {
        let items: Vec<String> = l.iter().map(Track::json).collect();
        format!("{{\"list\":\"{name}\",\"items\":[{}]}}", items.join(","))
    }

    fn publish(&mut self) {
        let s = self.state();
        if s != self.sent {
            self.shout(&format!("{{\"state\":{s}}}"), None);
            self.sent = s;
        }
    }

    fn save_likes(&self) {
        let f = likes_file();
        let _ = f.parent().map(std::fs::create_dir_all);
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        let body: String = self
            .likes
            .iter()
            .map(|t| {
                format!(
                    "{}\t{}\t{}\t{}\n",
                    t.id,
                    clean(&t.title),
                    clean(&t.by),
                    t.dur
                )
            })
            .collect();
        let _ = std::fs::write(f, body);
    }

    fn command(&mut self, line: &str, who: usize) {
        self.active = Instant::now();
        let (c, arg) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let arg = arg.trim();
        let num = arg.parse::<f64>().ok().filter(|n| n.is_finite());
        match (c, num) {
            ("watch", _) => {
                if let Some(cl) = self.cl[who].as_mut() {
                    cl.watch = true;
                }
                let s = format!("{{\"state\":{}}}", self.state());
                self.tell(who, &s);
            }
            ("state", _) => {
                let s = format!("{{\"state\":{}}}", self.state());
                self.tell(who, &s);
            }
            // Two searches at once: everything (for the top result, albums,
            // artists, playlists) and songs only (twenty of them).
            ("search", _) if !arg.is_empty() => {
                self.search_seq += 1;
                self.search_half = None;
                for songs in [false, true] {
                    let params = if songs {
                        format!(",\"params\":{}", q(SONGS))
                    } else {
                        String::new()
                    };
                    let p = api(
                        Job::Search {
                            who,
                            seq: self.search_seq,
                            songs,
                        },
                        "search",
                        &format!("\"query\":{}{params}", q(arg)),
                        "",
                    );
                    self.run(p);
                }
            }
            // Signed in, fresh from the account; else the ones kept here.
            ("likes", _) if self.account => self.likes_job(Some(who)),
            ("likes", _) => self.send_likes(Some(who)),
            ("home", _) => self.feed(HOME, who),
            ("explore", _) => self.feed(EXPLORE, who),
            ("library", _) if self.account => {
                let p = api(
                    Job::Library(who),
                    "browse",
                    r#""browseId":"FEmusic_liked_playlists""#,
                    "",
                );
                self.run(p);
            }
            ("history", _) if self.account => {
                let p = api(
                    Job::History(who),
                    "browse",
                    r#""browseId":"FEmusic_history""#,
                    "",
                );
                self.run(p);
            }
            ("library" | "history", _) => self.err("sign in to see your library", Some(who)),
            ("open", _)
                if !arg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => {}
            // An artist: their Songs playlist, found on their page.
            ("open", _) if arg.starts_with("UC") => {
                self.open_title.clear();
                let p = api(
                    Job::Artist(who),
                    "browse",
                    &format!("\"browseId\":{}", q(arg)),
                    "",
                );
                self.run(p);
            }
            ("open", _) if !arg.is_empty() => {
                self.open_title.clear();
                self.page(
                    To::Open(who),
                    0,
                    &format!("\"browseId\":{}", q(&browse_id(arg))),
                    String::new(),
                );
            }
            // The song playing: LRCLIB's synced lyrics, else YouTube Music's own.
            ("lyrics", _) => {
                let Some(t) = self.queue.get(self.at).cloned() else {
                    return self.tell(who, "{\"lyrics\":{}}");
                };
                if let Some(m) = self.lyrics.get(&t.id).cloned() {
                    return self.tell(who, &m);
                }
                if self.lyr.id == t.id {
                    return self.lyr.who.push(who);
                }
                self.lyr = Lyr {
                    id: t.id.clone(),
                    who: vec![who],
                    ..Lyr::default()
                };
                let s = self.streams.get(&t.id);
                let or = |a: Option<&String>, b: &str| {
                    a.filter(|a| !a.is_empty())
                        .map_or(b, |a| a.as_str())
                        .to_owned()
                };
                let title = or(s.map(|s| &s.title), &t.title);
                let by = or(s.map(|s| &s.by), &t.by);
                let by = by.split(" • ").next().unwrap_or("");
                let url = format!(
                    "https://lrclib.net/api/search?track_name={}&artist_name={}",
                    enc(&title),
                    enc(by)
                );
                let lrc = spawn(
                    Job::Lrc(t.id.clone()),
                    "curl",
                    &[
                        "-sfm",
                        "10",
                        "--compressed",
                        "-A",
                        "aosmusic (https://github.com/abzu-studio/agent-os)",
                        &url,
                    ],
                );
                self.run(lrc);
                let tab = api(
                    Job::LyrTab(t.id.clone()),
                    "next",
                    &format!("\"videoId\":{},{MIX}", q(&t.id)),
                    "",
                );
                self.run(tab);
            }
            // Up next: play a song next, drop one, shuffle the rest or clear it.
            ("add", _) if video_id(arg) => {
                let t = self.known.get(arg).cloned().unwrap_or(Track {
                    id: arg.into(),
                    ..Track::default()
                });
                if self.queue.is_empty() {
                    self.queue = vec![t];
                    return self.start(0, 0.0);
                }
                let at = self.at + 1;
                let mut i = at;
                while i < self.queue.len() {
                    if self.queue[i].id == arg {
                        self.queue.remove(i);
                    } else {
                        i += 1;
                    }
                }
                self.queue.insert(at.min(self.queue.len()), t);
                self.resolve(arg);
                self.publish();
            }
            ("drop", Some(n)) if n >= 0.0 => {
                let i = self.at + 1 + n as usize;
                if i < self.queue.len() {
                    self.queue.remove(i);
                    self.prefetch();
                    self.publish();
                }
            }
            ("shuffle", _) => {
                let mut x = (now().fract() * 1e9) as u64 | 1;
                for i in (self.at + 2..self.queue.len()).rev() {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let j = self.at + 1 + (x % (i - self.at) as u64) as usize;
                    self.queue.swap(i, j);
                }
                self.prefetch();
                self.publish();
            }
            ("clear", _) => {
                self.queue.truncate(self.at + 1);
                self.radio_more = None;
                self.radio_for = self
                    .queue
                    .get(self.at)
                    .map(|t| t.id.clone())
                    .unwrap_or_default();
                self.publish();
            }
            // Google's sign-in page on the desktop; `login` reports back.
            ("login", _) if !self.procs.iter().any(|p| matches!(p.job, Job::Login)) => {
                let me = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or("aosmusic".into());
                let p = spawn(Job::Login, &me, &["login"]);
                self.run(p);
            }
            ("login", _) => {}
            ("logout", _) => {
                let _ = std::fs::remove_file(jar());
                self.account();
            }
            ("account", _) => self.account(),
            ("play", _) if !arg.is_empty() => {
                let (id, list) = arg.split_once(' ').unwrap_or((arg, ""));
                if !video_id(id) {
                    return self.err("not a song id", Some(who));
                }
                let from = match list {
                    // Through the likes, newest first, as the likes list shows them.
                    "LM" => self.likes.iter().rev().cloned().collect(),
                    "open" => self.open.clone(),
                    _ => Vec::new(),
                };
                self.radio_more = None;
                if from.iter().any(|t| t.id == id) {
                    self.queue = from;
                    self.radio_for = list.into();
                } else {
                    let t = self.known.get(id).cloned().unwrap_or(Track {
                        id: id.into(),
                        ..Track::default()
                    });
                    self.queue = vec![t];
                    self.radio_for.clear();
                }
                let i = self.queue.iter().position(|t| t.id == id).unwrap_or(0);
                self.retried = false;
                self.start(i, 0.0);
            }
            ("toggle" | "play" | "pause", _) => {
                let pause = match c {
                    "toggle" => !self.paused,
                    "pause" => true,
                    _ => false,
                };
                match &mut self.mpv {
                    Some(m) if self.loaded.is_some() => {
                        m.set("pause", if pause { "true" } else { "false" })
                    }
                    // mpv quit while idle: pick the song up where it was.
                    _ if !pause && self.want.is_none() => self.start(self.at, self.pos),
                    _ => {}
                }
            }
            ("next", _) => self.start(self.at + 1, 0.0),
            ("prev", _) => {
                if self.pos > 3.0 || self.at == 0 {
                    if let Some(m) = &mut self.mpv {
                        m.set("time-pos", "0");
                    }
                } else {
                    self.start(self.at - 1, 0.0);
                }
            }
            ("up", Some(n)) if n >= 0.0 => self.start(self.at + 1 + n as usize, 0.0),
            ("seek", Some(n)) => match &mut self.mpv {
                Some(m) if self.ready => m.set("time-pos", &n.max(0.0).to_string()),
                // Still opening: mpv drops a seek now, so apply it once open.
                _ => self.from = n.max(0.0),
            },
            ("vol", Some(n)) => {
                self.vol = n.clamp(0.0, 100.0);
                if let Some(m) = &mut self.mpv {
                    m.set("volume", &self.vol.to_string());
                }
                self.publish();
            }
            ("like", _) => {
                let Some(t) = self.queue.get(self.at).cloned() else {
                    return;
                };
                let id = t.id.clone();
                match self.likes.iter().position(|l| l.id == t.id) {
                    Some(i) => drop(self.likes.remove(i)),
                    None => {
                        let s = self.streams.get(&t.id);
                        let or = |a: Option<&String>, b: String| {
                            a.filter(|a| !a.is_empty()).cloned().unwrap_or(b)
                        };
                        self.likes.push(Track {
                            title: or(s.map(|s| &s.title), t.title),
                            by: or(s.map(|s| &s.by), t.by),
                            dur: if t.dur.is_empty() && self.dur > 0.0 {
                                clock(self.dur)
                            } else {
                                t.dur.clone()
                            },
                            ..t
                        });
                    }
                }
                if self.account {
                    let ep = if self.likes.iter().any(|l| l.id == id) {
                        "like/like"
                    } else {
                        "like/removelike"
                    };
                    let p = api(
                        Job::Quiet,
                        ep,
                        &format!("\"target\":{{\"videoId\":{}}}", q(&id)),
                        "",
                    );
                    self.run(p);
                } else {
                    self.save_likes();
                }
                self.publish();
            }
            // Skip it, and never queue it again; signed in, tell the account.
            ("dislike", _) => {
                let Some(id) = self.queue.get(self.at).map(|t| t.id.clone()) else {
                    return;
                };
                if self.disliked.insert(id.clone()) {
                    let _ = std::fs::create_dir_all(data());
                    let _ = std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(disliked_file())
                        .and_then(|mut f| writeln!(f, "{id}"));
                }
                if let Some(i) = self.likes.iter().position(|l| l.id == id) {
                    self.likes.remove(i);
                    if !self.account {
                        self.save_likes();
                    }
                }
                if self.account {
                    let p = api(
                        Job::Quiet,
                        "like/dislike",
                        &format!("\"target\":{{\"videoId\":{}}}", q(&id)),
                        "",
                    );
                    self.run(p);
                }
                self.start(self.at + 1, 0.0);
            }
            ("quit", _) => self.stop(),
            _ => self.err(&format!("unknown command: {line}"), Some(who)),
        }
    }

    fn send_likes(&mut self, who: Option<usize>) {
        let items: Vec<String> = self.likes.iter().rev().map(Track::json).collect();
        self.shout(
            &format!("{{\"list\":\"likes\",\"items\":[{}]}}", items.join(",")),
            who,
        );
    }
    fn likes_job(&mut self, who: Option<usize>) {
        self.page(To::Likes(who), 0, r#""browseId":"VLLM""#, String::new());
    }
    /// Signed in or out (again): likes, feed and library follow the account.
    fn account(&mut self) {
        self.account = jar().exists();
        self.feeds.iter_mut().for_each(|f| f.at = None);
        if self.account {
            self.likes_job(None);
        } else {
            self.likes = load_likes();
        }
        // Watchers fetch the feed again, for the new account.
        self.shout("{\"list\":\"home\",\"shelves\":null}", None);
        self.publish();
    }

    fn stop(&mut self) {
        if let Some(mut m) = self.mpv.take() {
            m.cmd("[\"quit\"]");
            let _ = m.kid.wait();
        }
        self.loaded = None;
        self.want = None;
        self.paused = true;
        self.publish();
    }

    fn mpv_event(&mut self, m: &J) {
        match m.get("event").str() {
            "property-change" => {
                let v = m.get("data");
                match m.get("name").str() {
                    "pause" => self.paused = v.truthy(),
                    "volume" => self.vol = v.num().unwrap_or(self.vol),
                    "time-pos" if self.ready => self.pos = v.num().unwrap_or(self.pos),
                    "duration" if self.ready => self.dur = v.num().unwrap_or(0.0),
                    _ => {}
                }
            }
            "file-loaded" => {
                self.ready = true;
                if self.from > 0.0
                    && let Some(m) = &mut self.mpv
                {
                    m.set("time-pos", &self.from.to_string());
                }
                self.from = 0.0;
                self.publish();
            }
            "playback-restart" => self.retried = false,
            // A song we replaced also ends ("stop"); only these two matter.
            "end-file" if self.want.is_none() => match m.get("reason").str() {
                "eof" => {
                    self.loaded = None;
                    self.start(self.at + 1, 0.0);
                }
                "error" => {
                    // Most likely the stream expired during a long pause:
                    // fetch a fresh one once and carry on where it was.
                    let id = self.loaded.take().unwrap_or_default();
                    self.streams.remove(&id);
                    if !self.retried && !id.is_empty() {
                        self.retried = true;
                        self.start(self.at, self.pos);
                    } else {
                        self.err("YouTube refused the stream", None);
                        self.publish();
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn finished(&mut self, p: Proc, ok: bool) {
        let out = String::from_utf8_lossy(&p.buf).into_owned();
        match p.job {
            Job::Resolve(id) => {
                let l: Vec<&str> = out.lines().collect();
                if !ok || l.len() < 7 || !l[0].starts_with("http") {
                    if self.want.as_deref() == Some(&id) {
                        self.want = None;
                        self.err("couldn't get that song from YouTube", None);
                        self.publish();
                    }
                    return;
                }
                let thumbs = J::parse(l[6]).unwrap_or_default();
                let square = thumbs
                    .arr()
                    .iter()
                    .filter(|t| {
                        t.get("width")
                            .num()
                            .is_some_and(|w| Some(w) == t.get("height").num())
                    })
                    .max_by_key(|t| t.get("width").num().unwrap_or(0.0) as u64);
                let art = match square.map(|t| t.get("url").str()) {
                    Some(u) if u.contains("googleusercontent.com") => {
                        u.split("=w").next().unwrap_or(u).to_owned() + "=w600-h600-l90-rj"
                    }
                    _ => format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
                };
                let file = scratch().join(format!("{id}.jpg")).display().to_string();
                let curl = spawn(Job::Quiet, "curl", &["-fsSo", &file, &art]);
                if let Ok(c) = curl {
                    self.procs.push(c);
                }
                let na = |s: &str| {
                    if s == "NA" {
                        String::new()
                    } else {
                        s.to_owned()
                    }
                };
                self.streams.insert(
                    id,
                    Stream {
                        url: l[0].into(),
                        at: l[1].parse().unwrap_or(0.0),
                        agent: na(l[2]),
                        title: na(l[3]),
                        by: na(l[4]).trim_end_matches(" - Topic").to_owned(),
                        album: na(l[5]),
                        art,
                        got: Instant::now(),
                    },
                );
                self.load();
                self.publish();
            }
            Job::Search { who, seq, songs } if seq == self.search_seq => {
                let l = yt::rows(&J::parse(&out).unwrap_or_default());
                let Some((_, other)) = self.search_half.take() else {
                    self.search_half = Some((songs, l));
                    return;
                };
                let (mut all, songs) = if songs { (other, l) } else { (l, other) };
                // An artist's top result lists their songs without their name.
                if let Some(a) = all.first().filter(|a| a.open.starts_with("UC")).cloned() {
                    all.iter_mut()
                        .filter(|t| t.by.is_empty())
                        .for_each(|t| t.by.clone_from(&a.title));
                }
                // The top result, its songs and the songs only search, then albums, artists and playlists.
                let mut r: Vec<Track> = Vec::new();
                for t in all
                    .iter()
                    .take(1)
                    .chain(all.iter().filter(|t| t.song))
                    .chain(&songs)
                    .chain(all.iter().filter(|t| !t.open.is_empty()))
                {
                    if !r.iter().any(|x| x.id == t.id && x.open == t.open) {
                        r.push(t.clone());
                    }
                }
                self.learn(&r);
                let m = self.list("search", &r);
                self.shout(&m, Some(who));
            }
            Job::Search { .. } => {}
            Job::Radio => {
                let j = J::parse(&out).unwrap_or_default();
                let l = yt::rows(&j);
                self.learn(&l);
                for t in l.into_iter().filter(|t| !t.id.is_empty()) {
                    if !self.disliked.contains(&t.id) && !self.queue.iter().any(|q| q.id == t.id) {
                        self.queue.push(t);
                    }
                }
                self.radio_more = yt::more(&j).map(String::from);
                if let Some(n) = self.queue.get(self.at + 1).map(|t| t.id.clone()) {
                    self.resolve(&n);
                }
                self.publish();
            }
            Job::Page {
                to: To::Open(who),
                n: 0,
                ..
            } if !ok => self.err("couldn't open that", Some(who)),
            Job::Page { to, n, visitor } => {
                let j = J::parse(&out).unwrap_or_default();
                let mut visitor = visitor;
                if n == 0 {
                    match to {
                        To::Open(_) => self.open_new.clear(),
                        To::Likes(_) => self.likes_new.clear(),
                    }
                    visitor = j.get("responseContext").get("visitorData").str().into();
                }
                // The first page's list (and its token) is its shelf, not the
                // carousels or suggestions beside it.
                let shelf = match n {
                    0 => [
                        yt::first(&j, "musicPlaylistShelfRenderer"),
                        yt::first(&j, "musicShelfRenderer"),
                    ]
                    .into_iter()
                    .find(|s| !matches!(s, J::Null))
                    .unwrap_or(&j),
                    _ => &j,
                };
                let mut l: Vec<Track> = yt::rows(shelf)
                    .into_iter()
                    .filter(|t| !t.id.is_empty())
                    .collect();
                if n == 0 {
                    let (title, art, by) = yt::header(&j);
                    for t in &mut l {
                        if t.art.is_empty() {
                            t.art.clone_from(&art)
                        }
                        if t.by.is_empty() {
                            t.by.clone_from(&by)
                        }
                    }
                    if matches!(to, To::Open(_)) && self.open_title.is_empty() {
                        self.open_title = title;
                    }
                }
                self.learn(&l);
                let (acc, max) = match to {
                    To::Open(_) => (&mut self.open_new, 10),
                    To::Likes(_) => (&mut self.likes_new, 20),
                };
                let grew = !l.is_empty();
                acc.extend(l);
                if let Some(t) = yt::more(shelf).filter(|_| ok && grew && n + 1 < max) {
                    let body = format!("\"continuation\":{}", q(t));
                    return self.page(to, n + 1, &body, visitor);
                }
                match to {
                    To::Open(who) => {
                        self.open = std::mem::take(&mut self.open_new);
                        let m = self.list("open", &self.open);
                        let m = m.replacen(',', &format!(",\"title\":{},", q(&self.open_title)), 1);
                        self.tell(who, &m);
                    }
                    To::Likes(who) => {
                        if ok || n > 0 {
                            self.likes = std::mem::take(&mut self.likes_new)
                                .into_iter()
                                .rev()
                                .collect();
                            self.publish();
                        }
                        self.send_likes(who);
                    }
                }
            }
            Job::Artist(who) => {
                let (j, mut s) = (J::parse(&out).unwrap_or_default(), Vec::new());
                yt::all(&j, "musicShelfRenderer", &mut s);
                let mut b = Vec::new();
                s.iter().for_each(|s| yt::all(s, "browseId", &mut b));
                match b.iter().map(|b| b.str()).find(|b| b.starts_with("VL")) {
                    Some(l) => {
                        self.open_title = yt::header(&j).0;
                        let body = format!("\"browseId\":{}", q(l));
                        self.page(To::Open(who), 0, &body, String::new());
                    }
                    None => self.err("no songs for that artist", Some(who)),
                }
            }
            Job::Feed(f, n) => {
                let j = J::parse(&out).unwrap_or_default();
                let feed = &mut self.feeds[f];
                if n == 0 {
                    feed.new.clear();
                }
                if ok {
                    for s in yt::shelves(&j) {
                        // Explore and Charts share a shelf or two.
                        if !feed
                            .new
                            .iter()
                            .any(|o| o.split(",\"items\"").next() == s.split(",\"items\"").next())
                        {
                            feed.new.push(s);
                        }
                    }
                    if n == 0 {
                        feed.visitor = j.get("responseContext").get("visitorData").str().into();
                        if f == HOME && self.account && !yt::signed_in(&out) {
                            self.err("YouTube signed this machine out: sign in again", None);
                        }
                    }
                }
                let next = match f {
                    // Signed out the first page has two or three shelves: take two more pages.
                    HOME => yt::more(&j)
                        .filter(|_| ok && n < 2)
                        .map(|t| format!("browse?ctoken={0}&continuation={0}&type=next", enc(t))),
                    // Explore, then the charts.
                    _ => (n == 0).then(|| "browse".into()),
                };
                if let Some(ep) = next {
                    let body = if f == EXPLORE {
                        r#""browseId":"FEmusic_charts""#
                    } else {
                        ""
                    };
                    let p = api(
                        Job::Feed(f, n + 1),
                        &ep,
                        body,
                        &self.feeds[f].visitor.clone(),
                    );
                    return self.run(p);
                }
                let feed = &mut self.feeds[f];
                if !feed.new.is_empty() {
                    feed.shelves = std::mem::take(&mut feed.new);
                    feed.at = Some(Instant::now());
                }
                let m = self.feed_msg(f);
                for who in std::mem::take(&mut self.feeds[f].wait) {
                    self.tell(who, &m);
                }
            }
            Job::Library(who) => {
                let l = yt::rows(&J::parse(&out).unwrap_or_default());
                let m = self.list("library", &l);
                self.tell(who, &m);
            }
            Job::History(who) => {
                let l: Vec<Track> = yt::rows(&J::parse(&out).unwrap_or_default())
                    .into_iter()
                    .filter(|t| !t.id.is_empty())
                    .collect();
                self.learn(&l);
                let m = self.list("history", &l);
                self.tell(who, &m);
            }
            Job::Lrc(id) if id == self.lyr.id => {
                let dur = match self.loaded.as_deref() == Some(id.as_str()) && self.dur > 0.0 {
                    true => self.dur,
                    false => self.queue.get(self.at).map_or(0.0, |t| secs(&t.dur)),
                };
                self.lyr.lrc = Some(yt::lrclib(&J::parse(&out).unwrap_or_default(), dur));
                self.lyr_done();
            }
            Job::LyrTab(id) if id == self.lyr.id => {
                match yt::lyrics_id(&J::parse(&out).unwrap_or_default()) {
                    Some(b) => {
                        let p = api(
                            Job::LyrText(id),
                            "browse",
                            &format!("\"browseId\":{}", q(b)),
                            "",
                        );
                        self.run(p);
                    }
                    None => {
                        self.lyr.yt = Some(String::new());
                        self.lyr_done();
                    }
                }
            }
            Job::LyrText(id) if id == self.lyr.id => {
                self.lyr.yt = Some(yt::lyrics_text(&J::parse(&out).unwrap_or_default()));
                self.lyr_done();
            }
            Job::Lrc(_) | Job::LyrTab(_) | Job::LyrText(_) => {}
            Job::Login if !ok => self.err("Sign-in didn't finish", None),
            Job::Login | Job::Quiet => {}
        }
    }

    fn tick(&mut self) {
        self.load();
        if self.watchers() || (self.loaded.is_some() && !self.paused) || self.want.is_some() {
            self.active = Instant::now();
        } else if self.mpv.is_some() && self.active.elapsed() > IDLE {
            self.stop();
        }
        if self.watchers() {
            self.publish();
        }
    }
}

fn load_likes() -> Vec<Track> {
    std::fs::read_to_string(likes_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let id = f.next().filter(|i| video_id(i))?.to_owned();
            let mut g = || f.next().unwrap_or("").to_owned();
            Some(Track {
                id,
                title: g(),
                by: g(),
                dur: g(),
                ..Track::default()
            })
        })
        .collect()
}

fn serve() -> io::Result<()> {
    let ln = listener()?;
    ln.set_nonblocking(true)?;
    std::fs::create_dir_all(scratch())?;
    let mut d = Daemon {
        cl: Vec::new(),
        mpv: None,
        procs: Vec::new(),
        queue: Vec::new(),
        at: 0,
        loaded: None,
        want: None,
        from: 0.0,
        ready: false,
        streams: HashMap::new(),
        radio_for: String::new(),
        radio_more: None,
        known: HashMap::new(),
        search_seq: 0,
        search_half: None,
        likes: Vec::new(),
        open: Vec::new(),
        open_new: Vec::new(),
        open_title: String::new(),
        likes_new: Vec::new(),
        disliked: std::fs::read_to_string(disliked_file())
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect(),
        account: false,
        feeds: Default::default(),
        lyr: Lyr::default(),
        lyrics: HashMap::new(),
        paused: true,
        vol: 100.0,
        pos: 0.0,
        dur: 0.0,
        retried: false,
        sent: String::new(),
        active: Instant::now(),
    };
    d.account();
    loop {
        let (accept, ready, mpv, done) = {
            let live: Vec<usize> = (0..d.cl.len()).filter(|&i| d.cl[i].is_some()).collect();
            let mut fds = vec![PollFd::new(&ln, PollFlags::IN)];
            fds.extend(
                d.cl.iter()
                    .flatten()
                    .map(|c| PollFd::new(&c.s, PollFlags::IN)),
            );
            fds.extend(d.procs.iter().map(|p| PollFd::new(&p.out, PollFlags::IN)));
            if let Some(m) = &d.mpv {
                fds.push(PollFd::new(&m.s, PollFlags::IN));
            }
            let busy = d.mpv.is_some() || !d.procs.is_empty() || d.want.is_some();
            let wait = if busy {
                Duration::from_millis(250)
            } else {
                LINGER.saturating_sub(d.active.elapsed())
            };
            let t = Timespec::try_from(wait).unwrap_or(Timespec {
                tv_sec: 1,
                tv_nsec: 0,
            });
            match poll(&mut fds, Some(&t)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |f: &PollFd| !f.revents().is_empty();
            let n = live.len();
            let ready: Vec<usize> = live
                .iter()
                .zip(&fds[1..])
                .filter(|(_, f)| r(f))
                .map(|(&i, _)| i)
                .collect();
            let done: Vec<usize> = (0..d.procs.len()).filter(|&i| r(&fds[1 + n + i])).collect();
            (
                r(&fds[0]),
                ready,
                d.mpv.is_some() && fds.last().is_some_and(r),
                done,
            )
        };
        if accept {
            while let Ok((s, _)) = ln.accept() {
                let _ = s.set_nonblocking(true);
                let c = Some(Client {
                    s,
                    buf: Vec::new(),
                    watch: false,
                });
                match d.cl.iter().position(Option::is_none) {
                    Some(i) => d.cl[i] = c,
                    None => d.cl.push(c),
                }
            }
        }
        for i in ready {
            let mut b = [0; 4096];
            let Some(c) = d.cl[i].as_mut() else { continue };
            match c.s.read(&mut b) {
                Ok(0) => d.cl[i] = None,
                Ok(n) => {
                    c.buf.extend_from_slice(&b[..n]);
                    let mut lines = Vec::new();
                    while let Some(e) = c.buf.iter().position(|&x| x == b'\n') {
                        let l: Vec<u8> = c.buf.drain(..=e).collect();
                        lines.push(String::from_utf8_lossy(&l[..e]).into_owned());
                    }
                    if c.buf.len() > 65536 {
                        d.cl[i] = None;
                    }
                    for l in lines {
                        d.command(&l, i);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => d.cl[i] = None,
            }
        }
        // Readable process pipes, highest index first so swap_remove keeps the rest.
        for i in done.into_iter().rev() {
            let mut b = [0; 65536];
            match d.procs[i].out.read(&mut b) {
                Ok(n @ 1..) => d.procs[i].buf.extend_from_slice(&b[..n]),
                _ => {
                    let mut p = d.procs.swap_remove(i);
                    let ok = p.kid.wait().is_ok_and(|s| s.success());
                    d.finished(p, ok);
                }
            }
        }
        if mpv {
            match d.mpv.as_mut().map(Mpv::read) {
                Some(Ok(ms)) => ms.iter().for_each(|m| d.mpv_event(m)),
                _ => {
                    let _ = d.mpv.take().map(|mut m| m.kid.wait());
                    d.loaded = None;
                    d.paused = true;
                }
            }
        }
        d.tick();
        if d.mpv.is_none()
            && d.procs.is_empty()
            && d.cl.iter().all(Option::is_none)
            && d.active.elapsed() >= LINGER
        {
            let _ = std::fs::remove_dir_all(scratch());
            // Bound by hand (no systemd): leave no socket file behind.
            if std::env::var_os("LISTEN_FDS").is_none() {
                let _ = std::fs::remove_file(sock());
            }
            return Ok(());
        }
    }
}
