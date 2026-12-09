//! aosmusic: YouTube Music for Agent OS.
//!
//! YouTube Music has no API, so this plays it the legitimate way: its own web
//! player, in Brave, in a window parked on a hidden workspace. aosmusic drives
//! that page over the browser's DevTools pipe (fds 3 and 4, no TCP port that
//! other local programs could use) and serves the result on a Unix socket:
//! one text command per line in, JSON lines out. The iPad tab (aospad), the
//! keybinds and the picker are all clients. Brave publishes MPRIS itself, so
//! the mixer's Now playing and media keys see the song with no code here.
//!
//! On demand: systemd starts `aosmusic serve` on the first connection, the
//! browser starts on the first command that needs it, closes after ten
//! minutes without music or watchers, and the daemon exits soon after.

mod json;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use json::{J, q};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

const APP: &str = "https://music.youtube.com/";
/// Every selector of YouTube Music's page.
const YT: &str = include_str!("yt.js");
/// Paused or stopped this long with nobody watching: close the browser.
const IDLE: Duration = Duration::from_secs(600);
/// With the browser closed and no clients: exit.
const LINGER: Duration = Duration::from_secs(30);
/// The hidden search/likes tab closes after this long unused.
const BROWSE: Duration = Duration::from_secs(120);
const ACTS: [&str; 10] = [
    "toggle", "play", "pause", "next", "prev", "seek", "vol", "like", "skip", "up",
];

const USAGE: &str = "usage: aosmusic <command>
  toggle | play | pause | next | prev | like | skip   the player
  seek <seconds> | vol <0-100> | up <n>               position, volume, n-th song in Up next
  play <video id> [playlist id]                       play a song (in a playlist's order)
  search <words> | likes                              print results as JSON
  state                                               print the player as JSON
  pick                                                search and play from a menu (wofi)
  login                                               sign in to YouTube Music (once)
  quit                                                close the player";

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        Some("serve") => serve(),
        Some("login") => login(),
        Some("pick") => pick(),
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
fn sock() -> PathBuf {
    env_path("XDG_RUNTIME_DIR", std::env::temp_dir).join("aosmusic.sock")
}
fn profile() -> PathBuf {
    env_path("HOME", PathBuf::new).join(".local/share/aosmusic")
}
/// Wayland when there is one. A systemd unit lacks XDG_SESSION_TYPE, so
/// Brave's own guess would be XWayland (another window class, visible).
fn ozone() -> &'static str {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "--ozone-platform=wayland"
    } else {
        "--ozone-platform-hint=auto"
    }
}
fn browser() -> String {
    std::env::var("AOSMUSIC_BROWSER").unwrap_or_else(|_| "brave-origin".into())
}

// ---- client side ----------------------------------------------------------

/// Send one command; for the ones that answer, wait for and return the answer.
fn cli(line: &str) -> io::Result<Option<String>> {
    let mut s = UnixStream::connect(sock())?;
    s.write_all(format!("{line}\n").as_bytes())?;
    let want = match line.split(' ').next() {
        Some("state") => "{\"state\"",
        Some("search" | "likes") => "{\"list\"",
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
            if l.starts_with(want) {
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

fn pick() -> io::Result<()> {
    let Some(words) = wofi("YouTube Music", "")? else {
        return Ok(());
    };
    let r = J::parse(&cli(&format!("search {words}"))?.unwrap_or_default()).unwrap_or_default();
    let items = r.get("items").arr();
    let line = |t: &J| format!("{}  ·  {}", t.get("title").str(), t.get("by").str());
    let menu: String = items.iter().map(|t| line(t) + "\n").collect();
    if let Some(c) = wofi(&words, &menu)?
        && let Some(t) = items.iter().find(|t| line(t) == c)
    {
        cli(&format!("play {}", t.get("id").str()))?;
    }
    Ok(())
}

/// Sign in once, in a normal (visible) window of the player's own profile.
fn login() -> io::Result<()> {
    if sock().exists() {
        let _ = cli("quit");
        std::thread::sleep(Duration::from_secs(1));
    }
    Command::new(browser())
        .arg(format!("--user-data-dir={}", profile().display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            ozone(),
            "--new-window",
            APP,
        ])
        .spawn()?;
    println!("Sign in on YouTube Music in the window that opened, then close it.");
    Ok(())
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

/// What a DevTools reply is for.
enum Want {
    Targets,
    /// Attached to a page: the browse tab (true) or the player (false).
    Attach(bool),
    Created,
    State,
    Rows,
    Quiet,
}

/// A search or likes page being read: list name, who asked, give-up time,
/// last row count, URL.
struct Job(String, Option<usize>, Instant, usize, String);

struct Brave {
    kid: Child,
    tx: ChildStdin,
    rx: ChildStdout,
    buf: Vec<u8>,
    n: u64,
    want: HashMap<u64, Want>,
    /// DevTools session of the player page.
    main: Option<String>,
    /// The hidden tab searches and likes load in: target and session.
    tab: Option<(String, Option<String>)>,
    /// The URL the hidden tab was created with.
    opened: String,
    used: Instant,
    job: Option<Job>,
    /// Commands that arrived before the player page was attached.
    queued: Vec<String>,
    born: Instant,
    polled: Instant,
    rows_at: Instant,
}

impl Brave {
    fn start() -> io::Result<Brave> {
        // A new profile opens Brave's first-run page instead of the player,
        // in a visible window: that belongs to `login`, with a person there.
        if !profile().join("Local State").exists() {
            return Err(io::Error::other(
                "not set up yet: run `aosmusic login` on the desktop",
            ));
        }
        // The DevTools pipe is fds 3 and 4 of the browser: our stdin and
        // stdout pipes, moved there by sh (std can't map arbitrary fds).
        let mut kid = Command::new("sh")
            .arg("-c")
            .arg(r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#)
            .arg(browser())
            .arg(format!("--user-data-dir={}", profile().display()))
            .args([
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--autoplay-policy=no-user-gesture-required",
                // The window lives on a hidden workspace: keep the page awake.
                "--disable-renderer-backgrounding",
                "--disable-background-timer-throttling",
                "--disable-backgrounding-occluded-windows",
                ozone(),
            ])
            .arg(format!("--app={APP}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (tx, rx) = (kid.stdin.take().unwrap(), kid.stdout.take().unwrap());
        let long_ago = Instant::now() - Duration::from_secs(60);
        Ok(Brave {
            kid,
            tx,
            rx,
            buf: Vec::new(),
            n: 0,
            want: HashMap::new(),
            main: None,
            tab: None,
            opened: String::new(),
            used: Instant::now(),
            job: None,
            queued: Vec::new(),
            born: Instant::now(),
            polled: long_ago,
            rows_at: long_ago,
        })
    }

    fn send(&mut self, sess: Option<&str>, method: &str, params: &str, w: Want) {
        self.n += 1;
        let s = sess.map_or(String::new(), |s| format!(",\"sessionId\":{}", q(s)));
        let m = format!(
            "{{\"id\":{},\"method\":\"{method}\",\"params\":{params}{s}}}\0",
            self.n
        );
        if self.tx.write_all(m.as_bytes()).is_ok() {
            self.want.insert(self.n, w);
        }
    }

    /// Run `js` in a page after yt.js; the reply's value is a string.
    fn eval(&mut self, sess: Option<String>, js: &str, w: Want) {
        let p = format!(
            "{{\"expression\":{},\"returnByValue\":true}}",
            q(&format!("{YT};{js}"))
        );
        self.send(sess.as_deref(), "Runtime.evaluate", &p, w);
    }

    fn act(&mut self, c: &str, arg: &str) {
        let js = format!("aos.act({},{})", q(c), q(arg));
        self.eval(self.main.clone(), &js, Want::Quiet);
        self.polled -= Duration::from_secs(60); // show the result soon
    }

    /// Load a search or likes page in the hidden tab and read it when ready.
    fn browse(&mut self, url: &str, name: &str, who: Option<usize>) {
        self.used = Instant::now();
        self.job = Some(Job(
            name.into(),
            who,
            Instant::now() + Duration::from_secs(15),
            0,
            url.into(),
        ));
        match self.tab.clone() {
            None => {
                let p = format!("{{\"url\":{},\"hidden\":true,\"background\":true}}", q(url));
                self.send(None, "Target.createTarget", &p, Want::Created);
                self.tab = Some((String::new(), None));
                self.opened = url.into();
            }
            Some((_, s @ Some(_))) => {
                // Mark the old page so its rows aren't read as the new ones.
                self.eval(s.clone(), "window.aosStale=1", Want::Quiet);
                self.send(
                    s.as_deref(),
                    "Page.navigate",
                    &format!("{{\"url\":{}}}", q(url)),
                    Want::Quiet,
                );
            }
            Some((_, None)) => {} // still opening; it loads the newest job's URL below
        }
    }

    /// Complete DevTools messages that have arrived. Err: the browser is gone.
    fn read(&mut self) -> io::Result<Vec<J>> {
        let mut b = [0; 65536];
        let n = self.rx.read(&mut b)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.buf.extend_from_slice(&b[..n]);
        let mut out = Vec::new();
        while let Some(i) = self.buf.iter().position(|&c| c == 0) {
            let m: Vec<u8> = self.buf.drain(..=i).collect();
            out.extend(J::parse(&String::from_utf8_lossy(&m[..i])));
        }
        Ok(out)
    }

    fn close(mut self) {
        self.send(None, "Browser.close", "{}", Want::Quiet);
        drop(self.tx);
        let _ = self.kid.wait();
    }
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

fn token(s: &str, len: Option<usize>) -> bool {
    !s.is_empty()
        && len.is_none_or(|l| s.len() == l)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

struct Daemon {
    cl: Vec<Option<Client>>,
    br: Option<Brave>,
    /// The player as the page last reported it (yt.js `state()`), or null.
    state: String,
    playing: bool,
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

    fn command(&mut self, line: &str, who: usize) {
        self.active = Instant::now();
        let (c, arg) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let arg = arg.trim();
        match c {
            "watch" | "state" => {
                if c == "watch"
                    && let Some(cl) = self.cl[who].as_mut()
                {
                    cl.watch = true;
                }
                let s = format!("{{\"state\":{}}}", self.state);
                self.tell(who, &s);
                return;
            }
            "quit" => {
                if let Some(b) = self.br.take() {
                    b.close();
                }
                self.gone();
                return;
            }
            _ => {}
        }
        let known = matches!(c, "search" | "likes") || ACTS.contains(&c);
        if !known {
            return self.tell(
                who,
                &format!("{{\"err\":{}}}", q(&format!("unknown command: {c}"))),
            );
        }
        if self.br.is_none() {
            match Brave::start() {
                Ok(b) => self.br = Some(b),
                Err(e) => {
                    return self.shout(&format!("{{\"err\":{}}}", q(&e.to_string())), Some(who));
                }
            }
        }
        let b = self.br.as_mut().unwrap();
        match c {
            "search" if !arg.is_empty() => {
                b.browse(&format!("{APP}search?q={}", enc(arg)), "search", Some(who))
            }
            "likes" => b.browse(&format!("{APP}playlist?list=LM"), "likes", Some(who)),
            _ if b.main.is_none() => b.queued.push(line.into()),
            "play" if !arg.is_empty() => {
                let (id, list) = arg.split_once(' ').unwrap_or((arg, ""));
                if token(id, Some(11)) && (list.is_empty() || token(list, None)) {
                    let l = if list.is_empty() {
                        String::new()
                    } else {
                        format!("&list={list}")
                    };
                    let p = format!("{{\"url\":\"{APP}watch?v={id}{l}\"}}");
                    b.send(b.main.clone().as_deref(), "Page.navigate", &p, Want::Quiet);
                }
            }
            _ => b.act(c, arg),
        }
    }

    fn gone(&mut self) {
        self.br = None;
        self.playing = false;
        self.state = "null".into();
        self.shout("{\"state\":null}", None);
    }

    /// A DevTools message from the browser.
    fn devtools(&mut self, m: J) {
        let Some(b) = self.br.as_mut() else { return };
        let Some(w) = m.get("id").num().and_then(|i| b.want.remove(&(i as u64))) else {
            return;
        };
        let r = m.get("result");
        match w {
            Want::Targets => {
                let tab = b.tab.as_ref().map(|t| t.0.clone());
                if let Some(t) = r.get("targetInfos").arr().iter().find(|t| {
                    t.get("type").str() == "page"
                        && t.get("url").str().starts_with(APP)
                        && Some(t.get("targetId").str()) != tab.as_deref()
                }) {
                    let p = format!(
                        "{{\"targetId\":{},\"flatten\":true}}",
                        q(t.get("targetId").str())
                    );
                    b.send(None, "Target.attachToTarget", &p, Want::Attach(false));
                }
            }
            Want::Created => {
                let id = r.get("targetId").str().to_owned();
                let p = format!("{{\"targetId\":{},\"flatten\":true}}", q(&id));
                b.tab = Some((id, None));
                b.send(None, "Target.attachToTarget", &p, Want::Attach(true));
            }
            Want::Attach(tab) => {
                let s = r.get("sessionId").str().to_owned();
                if s.is_empty() {
                    if tab {
                        b.tab = None;
                    }
                    return;
                }
                if tab {
                    b.tab.as_mut().unwrap().1 = Some(s);
                    // A newer search came in while the tab was opening.
                    if let Some(j) = &b.job
                        && j.4 != b.opened
                    {
                        let (url, name, who) = (j.4.clone(), j.0.clone(), j.1);
                        b.browse(&url, &name, who);
                    }
                } else {
                    b.main = Some(s);
                    for l in std::mem::take(&mut b.queued) {
                        self.command(&l, usize::MAX);
                    }
                }
            }
            Want::State => {
                let v = r.get("result").get("value").str();
                let s = if v.is_empty() { "null" } else { v };
                if s != self.state {
                    self.playing = J::parse(s).is_some_and(|j| j.get("playing").truthy());
                    self.state = s.to_owned();
                    self.shout(&format!("{{\"state\":{s}}}"), None);
                }
            }
            Want::Rows => {
                let v = r.get("result").get("value").str();
                let n = J::parse(v).map_or(0, |j| j.arr().len());
                let Some(job) = b.job.as_mut() else { return };
                let late = Instant::now() > job.2;
                // Done when the rows stop changing between two reads (YouTube
                // fills its page in steps), or at the deadline.
                if (n > 0 && n == job.3) || late {
                    let Job(name, who, ..) = b.job.take().unwrap();
                    let items = if v.starts_with('[') { v } else { "[]" };
                    let line = format!("{{\"list\":{},\"items\":{items}}}", q(&name));
                    self.shout(&line, who);
                } else {
                    job.3 = n;
                }
            }
            Want::Quiet => {}
        }
    }

    /// Timed work while the browser runs.
    fn tick(&mut self) {
        let watching = self.watchers();
        let Some(b) = self.br.as_mut() else { return };
        let now = Instant::now();
        let busy = |b: &Brave, w: fn(&Want) -> bool| b.want.values().any(w);
        if b.main.is_none() && now - b.born > Duration::from_secs(20) {
            // Brave showed something else (a first-run page): a person's job.
            self.br.take().unwrap().close();
            self.gone();
            let e = "the player didn't open YouTube Music: run `aosmusic login` on the desktop";
            return self.shout(&format!("{{\"err\":{}}}", q(e)), None);
        }
        if b.main.is_none() {
            if !busy(b, |w| matches!(w, Want::Targets | Want::Attach(false)))
                && now - b.polled > Duration::from_millis(300)
            {
                b.polled = now;
                b.send(None, "Target.getTargets", "{}", Want::Targets);
            }
        } else if now - b.polled > Duration::from_millis(if watching { 500 } else { 3000 })
            && !busy(b, |w| matches!(w, Want::State))
        {
            b.polled = now;
            b.eval(b.main.clone(), "aos.state()", Want::State);
        }
        if let Some((_, s @ Some(_))) = b.tab.clone() {
            if b.job.is_some() {
                b.used = now;
                if now - b.rows_at > Duration::from_millis(400)
                    && !busy(b, |w| matches!(w, Want::Rows))
                {
                    b.rows_at = now;
                    b.eval(s, "window.aosStale?'null':aos.rows()", Want::Rows);
                }
            } else if now - b.used > BROWSE {
                let t = b.tab.take().unwrap().0;
                b.send(
                    None,
                    "Target.closeTarget",
                    &format!("{{\"targetId\":{}}}", q(&t)),
                    Want::Quiet,
                );
            }
        }
        if self.playing || watching {
            self.active = now;
        } else if now - self.active > IDLE
            && let Some(b) = self.br.take()
        {
            b.close();
            self.gone();
        }
    }
}

fn serve() -> io::Result<()> {
    let ln = listener()?;
    ln.set_nonblocking(true)?;
    let mut d = Daemon {
        cl: Vec::new(),
        br: None,
        state: "null".into(),
        playing: false,
        active: Instant::now(),
    };
    loop {
        let (accept, ready, brave) = {
            let mut fds = vec![PollFd::new(&ln, PollFlags::IN)];
            let live: Vec<usize> = (0..d.cl.len()).filter(|&i| d.cl[i].is_some()).collect();
            fds.extend(
                live.iter()
                    .map(|&i| PollFd::new(&d.cl[i].as_ref().unwrap().s, PollFlags::IN)),
            );
            if let Some(b) = &d.br {
                fds.push(PollFd::new(&b.rx, PollFlags::IN));
            }
            let wait = if d.br.is_some() {
                Duration::from_millis(100)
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
            let ready: Vec<usize> = live
                .iter()
                .zip(&fds[1..])
                .filter(|(_, f)| r(f))
                .map(|(&i, _)| i)
                .collect();
            (r(&fds[0]), ready, d.br.is_some() && r(fds.last().unwrap()))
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
        if brave {
            match d.br.as_mut().unwrap().read() {
                Ok(ms) => ms.into_iter().for_each(|m| d.devtools(m)),
                Err(_) => {
                    let _ = d.br.take().map(|mut b| b.kid.wait());
                    d.gone();
                }
            }
        }
        d.tick();
        if d.br.is_none() && d.cl.iter().all(Option::is_none) && d.active.elapsed() >= LINGER {
            return Ok(());
        }
    }
}
