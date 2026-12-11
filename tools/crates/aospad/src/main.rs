//! `aospad`: the Agent OS companion app, a web app served on the LAN for any
//! phone, tablet or browser.
//!
//! systemd holds the port (`aospad.socket`) and starts this on the first
//! connection; it exits after a minute without clients. Single-threaded: it
//! blocks in poll(2) on the listener and the clients. A device pairs once by
//! typing a code the desktop shows; it then holds its own key in a cookie,
//! and the desktop's Settings can forget it (see `aosset::companion`).
//!
//! Each tab is a module, switched on in `~/.config/aospad/config`. A module
//! starts when the first client opens its tab and stops when the last leaves,
//! so disabled or unopened tabs cost nothing.

mod activity;
mod blue;
mod clip;
mod desktop;
mod drop;
mod home;
mod line;
mod mixer;
mod palette;
mod settings;
mod snap;
mod task;
mod voice;

use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};

use aosset::companion;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
const TICK: Duration = Duration::from_millis(33);
const IDLE: Duration = Duration::from_secs(60);

/// A tab: state for a new client, messages from clients, and frames for all
/// of them every tick while any client has the tab open.
pub trait Module {
    fn hello(&mut self) -> Vec<Vec<u8>>;
    fn msg(&mut self, m: &[u8]);
    fn tick(&mut self, out: &mut Vec<Vec<u8>>);
}
type Open = fn() -> io::Result<Box<dyn Module>>;
/// (name, start, its page script).
const MODULES: [(&str, Open, &str); 15] = [
    // The first-run setup: the settings tab's page and module, shown as steps.
    ("setup", settings::open, include_str!("../web/settings.js")),
    ("home", home::open, include_str!("../web/home.js")),
    ("mixer", mixer::open, include_str!("../web/mixer.js")),
    ("task", task::open, include_str!("../web/task.js")),
    ("bluetooth", blue::open, include_str!("../web/bluetooth.js")),
    ("voice", voice::open, include_str!("../web/voice.js")),
    ("desktop", desktop::open, include_str!("../web/desktop.js")),
    (
        "music",
        || line::open("aosmusic.sock"),
        include_str!("../web/music.js"),
    ),
    ("clipboard", clip::open, include_str!("../web/clipboard.js")),
    ("palette", palette::open, include_str!("../web/palette.js")),
    (
        "settings",
        settings::open,
        include_str!("../web/settings.js"),
    ),
    (
        "activity",
        activity::open,
        include_str!("../web/activity.js"),
    ),
    ("snapshots", snap::open, include_str!("../web/snapshots.js")),
    ("airdrop", drop::open, include_str!("../web/airdrop.js")),
    (
        "cast",
        || line::open("aoscast.sock"),
        include_str!("../web/cast.js"),
    ),
];

struct Client {
    s: TcpStream,
    buf: Vec<u8>,
    /// The module whose WebSocket this is; None while still HTTP.
    m: Option<usize>,
    /// The paired device it speaks for: its key's hash.
    dev: Option<String>,
    born: Instant,
}

/// A code lives this long, allows this many guesses, and a new one is made at
/// most once a minute. After `STRIKES` codes in a row guessed wrong, pairing
/// pauses for an hour. The count lives in `$XDG_RUNTIME_DIR/aospad-strikes`, so
/// waiting for aospad to exit resets nothing. Each code shows on the desktop,
/// so a guesser is seen; at worst ~110 codes a day, a 1-in-3,000 chance.
const CODE_LIFE: Duration = Duration::from_secs(120);
const TRIES: u8 = 3;
const STRIKES: u8 = 5;
const PAUSE: Duration = Duration::from_secs(3600);

#[derive(Default)]
struct Pairing {
    code: Option<(String, Instant)>,
    tries: u8,
    made: Option<Instant>,
    /// notify-send runs, reaped as they finish.
    kids: Vec<Child>,
}

impl Pairing {
    /// Codes guessed wrong in a row; 0 once a pause is over.
    fn strikes() -> u8 {
        let f = runtime().join("aospad-strikes");
        let n = fs::read_to_string(&f)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let old = fs::metadata(&f)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e >= PAUSE));
        if n >= STRIKES && old { 0 } else { n }
    }

    fn paused(&self) -> bool {
        Self::strikes() >= STRIKES
    }

    /// Tell the desktop, as a notification.
    fn notify(&mut self, title: &str, body: &str) {
        self.kids
            .retain_mut(|k| k.try_wait().ok().flatten().is_none());
        if let Ok(k) = Command::new("notify-send")
            .args(["-a", "Companion app", "-u", "critical", "-t", "120000"])
            .args([title, body])
            .spawn()
        {
            self.kids.push(k);
        }
    }

    /// A device asks for a code: HTTP status.
    fn start(&mut self, who: &str) -> &'static str {
        let live = self
            .code
            .as_ref()
            .is_some_and(|c| c.1.elapsed() < CODE_LIFE);
        if self.paused() {
            "423 Locked"
        } else if live {
            "204 No Content"
        } else if self
            .made
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            "429 Too Many Requests"
        } else {
            let n = u32::from_le_bytes(random::<4>()) % 1_000_000;
            let code = format!("{n:06}");
            self.notify(
                &format!("Pairing code {} {}", &code[..3], &code[3..]),
                &format!("{who} wants to pair with the companion app. Type this code there. Not yours? Ignore it."),
            );
            (self.code, self.tries, self.made) =
                (Some((code, Instant::now())), 0, Some(Instant::now()));
            "204 No Content"
        }
    }

    /// A device types a code: its new key when right, else the HTTP status.
    fn check(&mut self, typed: &str, name: &str, who: &str) -> Result<String, &'static str> {
        if self.paused() {
            return Err("423 Locked");
        }
        let Some((code, made)) = self.code.take_if(|c| c.1.elapsed() < CODE_LIFE) else {
            return Err("410 Gone");
        };
        let same = typed.len() == code.len()
            && typed
                .bytes()
                .zip(code.bytes())
                .fold(0, |d, (a, b)| d | (a ^ b))
                == 0;
        if same {
            let key: String = random::<16>().iter().map(|x| format!("{x:02x}")).collect();
            companion::add(&hex(&sha1(key.as_bytes())), name)
                .map_err(|_| "500 Internal Server Error")?;
            let _ = fs::remove_file(runtime().join("aospad-strikes"));
            self.notify(
                "Device paired",
                &format!("{who} is paired. Settings, Companion lists it and can forget it."),
            );
            return Ok(key);
        }
        self.tries += 1;
        if self.tries < TRIES {
            self.code = Some((code, made));
            return Err("403 Forbidden");
        }
        let n = Self::strikes() + 1;
        let _ = fs::write(runtime().join("aospad-strikes"), n.to_string());
        if n >= STRIKES {
            self.notify(
                "Pairing paused",
                &format!("Wrong codes from {who}. Pairing stays paused for an hour."),
            );
        }
        Err("410 Gone")
    }
}

fn main() -> ExitCode {
    let r = match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("url") => {
            println!("{}", companion::address());
            Ok(())
        }
        Some(_) => {
            println!("usage: aospad [url]\n  url   print the address to open on a phone or tablet");
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("aospad: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn serve() -> io::Result<()> {
    let on = enabled();
    let mut pair = Pairing::default();
    let mut stamp = None;
    let (l, activated) = listener()?;
    l.set_nonblocking(true)?;
    let marker = runtime().join("aospad");
    let mut clients: Vec<Client> = Vec::new();
    let mut live: Vec<Option<Box<dyn Module>>> = MODULES.iter().map(|_| None).collect();
    let (mut next, mut quiet, mut marked) = (Instant::now(), Instant::now(), false);
    loop {
        let ticking = live.iter().any(Option::is_some);
        let wait = if ticking {
            Some(next.saturating_duration_since(Instant::now()))
        } else if clients.is_empty() {
            activated.then(|| IDLE.saturating_sub(quiet.elapsed()))
        } else {
            Some(Duration::from_secs(1))
        };
        if wait.is_some_and(|w| w.is_zero()) && !ticking {
            return Ok(());
        }
        let ready: Vec<bool> = {
            let mut fds = vec![PollFd::new(&l, PollFlags::IN)];
            fds.extend(clients.iter().map(|c| PollFd::new(&c.s, PollFlags::IN)));
            let ts = wait.map(|w| Timespec {
                tv_sec: w.as_secs() as _,
                tv_nsec: w.subsec_nanos() as _,
            });
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            fds.iter().map(|f| !f.revents().is_empty()).collect()
        };
        // Read every ready client; false drops it.
        let mut keep: Vec<bool> = clients
            .iter()
            .map(|c| c.m.is_some() || c.born.elapsed() < Duration::from_secs(10))
            .collect();
        for (i, c) in clients.iter_mut().enumerate() {
            if !ready[i + 1] {
                continue;
            }
            let mut b = [0; 4096];
            keep[i] = match c.s.read(&mut b) {
                Ok(n) if n > 0 => {
                    c.buf.extend_from_slice(&b[..n]);
                    match c.m {
                        None => http(c, &mut pair, &on, &mut live).unwrap_or(false),
                        Some(m) => ws(c, live[m].as_mut()),
                    }
                }
                _ => false,
            };
        }
        let mut k = keep.into_iter();
        clients.retain(|_| k.next().unwrap_or(false));
        if ready[0] {
            while let Ok((s, a)) = l.accept() {
                if lan(a.ip()) && s.set_nonblocking(false).is_ok() {
                    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
                    let _ = s.set_nodelay(true);
                    clients.push(Client {
                        s,
                        buf: Vec::new(),
                        m: None,
                        dev: None,
                        born: Instant::now(),
                    });
                }
            }
        }
        if ticking && next <= Instant::now() {
            next = Instant::now() + TICK;
            for (m, slot) in live.iter_mut().enumerate() {
                let mut out = Vec::new();
                if let Some(md) = slot {
                    md.tick(&mut out);
                }
                for f in out.iter().map(|p| frame(0x82, p)) {
                    clients.retain_mut(|c| c.m != Some(m) || c.s.write_all(&f).is_ok());
                }
            }
        }
        // A device forgotten in Settings loses its connections at once.
        let t = fs::metadata(companion::path())
            .and_then(|m| m.modified())
            .ok();
        if t != stamp {
            stamp = t;
            let all = companion::list();
            clients.retain(|c| {
                c.dev
                    .as_ref()
                    .is_none_or(|h| all.iter().any(|d| d.hash == *h))
            });
        }
        // Stop modules nobody has open.
        for (m, slot) in live.iter_mut().enumerate() {
            if slot.is_some() && !clients.iter().any(|c| c.m == Some(m)) {
                *slot = None;
            }
        }
        if !clients.is_empty() {
            quiet = Instant::now();
        }
        // The marker aosbar watches: present while the companion app is connected.
        let any = clients.iter().any(|c| c.m.is_some());
        if any != marked {
            marked = any;
            let _ = if any {
                fs::write(&marker, "")
            } else {
                fs::remove_file(&marker)
            };
        }
    }
}

/// Answer one HTTP request; true if the connection became a WebSocket.
fn http(
    c: &mut Client,
    pair: &mut Pairing,
    on: &[usize],
    live: &mut [Option<Box<dyn Module>>],
) -> io::Result<bool> {
    let Some(end) = c.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(c.buf.len() < 8192);
    };
    let req = String::from_utf8_lossy(&c.buf[..end]).into_owned();
    let head = |name: &str| {
        req.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
    };
    let (path, query) = req
        .split(' ')
        .nth(1)
        .unwrap_or_default()
        .split_once('?')
        .unwrap_or((req.split(' ').nth(1).unwrap_or_default(), ""));
    c.dev = paired(head("cookie").unwrap_or_default());
    let who = c.s.peer_addr().map_or("A device".into(), |a| {
        format!("{} at {}", query_name(query), a.ip().to_canonical())
    });
    let module = |n: &str| on.iter().copied().find(|&m| MODULES[m].0 == n);
    let rest = path.strip_prefix('/').unwrap_or_default();
    let mut cookie = String::new();
    let (status, kind, body): (&str, &str, Vec<u8>) = match rest {
        "" if c.dev.is_some() => ("200 OK", "text/html; charset=utf-8", page(on).into()),
        "" => (
            "200 OK",
            "text/html; charset=utf-8",
            theme(include_str!("../web/pair.html")).into(),
        ),
        "manifest.json" => ("200 OK", "application/manifest+json", manifest().into()),
        "icon.png" => ("200 OK", "image/png", icon()),
        "icon.svg" => ("200 OK", "image/svg+xml", icon_svg().into()),
        // The theme's colours alone: the page refreshes them on every reconnect.
        "theme" if c.dev.is_some() => ("200 OK", "text/plain", vars().into()),
        // The desktop's monospace (ttf-jetbrains-mono-nerd), so the companion app matches it.
        "mono.ttf"
            if let Ok(f) = fs::read("/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Medium.ttf") =>
        {
            c.s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: font/ttf\r\nContent-Length: {}\r\nCache-Control: max-age=31536000\r\nConnection: close\r\n\r\n", f.len()).as_bytes())?;
            c.s.write_all(&f)?;
            return Ok(false);
        }
        "pair" => (pair.start(&who), "text/plain", Vec::new()),
        r if let Some(code) = r.strip_prefix("pair/") => {
            match pair.check(code, &query_name(query), &who) {
                Ok(key) => {
                    cookie = format!(
                        "Set-Cookie: aospad={key}; Path=/; Max-Age=315360000; HttpOnly; SameSite=Strict\r\n"
                    );
                    ("200 OK", "text/plain", Vec::new())
                }
                Err(st) => (st, "text/plain", Vec::new()),
            }
        }
        // A page of the same origin only: another site's script gets no socket.
        r if c.dev.is_some()
            && head("origin").is_none_or(|o| o.split_once("://").map(|x| x.1) == head("host"))
            && let Some(m) = r.strip_prefix("ws/").and_then(module) =>
        {
            let Some(key) = head("sec-websocket-key") else {
                return Ok(false);
            };
            let accept = b64(&sha1(
                format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
            ));
            c.s.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").as_bytes())?;
            if live[m].is_none() {
                live[m] = Some(MODULES[m].1()?);
            }
            for f in live[m].as_mut().map(|md| md.hello()).unwrap_or_default() {
                c.s.write_all(&frame(0x82, &f))?;
            }
            c.buf.drain(..end + 4);
            c.m = Some(m);
            return Ok(true);
        }
        r if c.dev.is_some()
            && let Some(m) = r.strip_suffix(".js").and_then(module) =>
        {
            (
                "200 OK",
                "text/javascript; charset=utf-8",
                MODULES[m].2.into(),
            )
        }
        // Anything else, such as an address from before pairing by code, starts over.
        _ => {
            c.s.write_all(b"HTTP/1.1 302 Found\r\nLocation: /\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(false);
        }
    };
    c.s.write_all(format!("HTTP/1.1 {status}\r\n{cookie}Content-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n", body.len()).as_bytes())?;
    c.s.write_all(&body)?;
    Ok(false)
}

/// The paired device a request's cookie speaks for: its key's hash.
fn paired(cookies: &str) -> Option<String> {
    let key = cookies
        .split(';')
        .find_map(|c| c.trim().strip_prefix("aospad="))?;
    let h = hex(&sha1(key.as_bytes()));
    companion::list()
        .into_iter()
        .any(|d| {
            d.hash
                .bytes()
                .zip(h.bytes())
                .fold(0, |x, (a, b)| x | (a ^ b))
                == 0
        })
        .then_some(h)
}

/// The device's name for itself, `n=` in the query ("iPad").
fn query_name(q: &str) -> String {
    let v = q
        .split('&')
        .find_map(|kv| kv.strip_prefix("n="))
        .unwrap_or_default();
    let mut o = Vec::new();
    let mut b = v.bytes();
    while let Some(x) = b.next() {
        o.push(match x {
            b'%' => {
                let h = [b.next().unwrap_or(b'0'), b.next().unwrap_or(b'0')];
                std::str::from_utf8(&h)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .unwrap_or(b' ')
            }
            b'+' => b' ',
            x => x,
        });
    }
    let n: String = String::from_utf8_lossy(&o)
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(32)
        .collect();
    match n.trim() {
        "" => "A device".into(),
        n => n.into(),
    }
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    if fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_err()
    {
        // No randomness, no pairing: an all-zero key matches nothing paired with one.
        std::process::abort();
    }
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The installed app: full screen where the browser allows it, in the theme's colours.
fn manifest() -> String {
    let bg = rgb("background", 0x0b0c11);
    format!(
        r##"{{"id":"/","name":"Agent OS","short_name":"Agent OS","start_url":"/","scope":"/","display":"fullscreen","display_override":["fullscreen","standalone"],"orientation":"any","background_color":"{bg}","theme_color":"{bg}","icons":[{{"src":"icon.png","sizes":"180x180","type":"image/png"}},{{"src":"icon.svg","sizes":"any","type":"image/svg+xml","purpose":"any maskable"}}]}}"##
    )
}

/// A theme colour as "#rrggbb", or `or`.
fn rgb(name: &str, or: u32) -> String {
    colors()
        .into_iter()
        .find(|(k, _)| k == name)
        .map_or(format!("#{or:06x}"), |c| c.1)
}

/// The icon as a vector, for any size the launcher wants: the same tablet,
/// inside the maskable safe zone.
fn icon_svg() -> String {
    let (bg, edge, lit) = (
        rgb("dark_background", 0x13141c),
        rgb("bright_foreground", 0xc0caf5),
        rgb("accent", 0x8a93ff),
    );
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 180 180"><path fill="{bg}" d="M0 0h180v180H0z"/><path fill="{edge}" d="M51 38h78v104H51z"/><path fill="{bg}" d="M57 44h66v92H57z"/><path fill="{lit}" d="M64 51h52v72H64z"/></svg>"#
    )
}

/// The theme's colours, as (name, "#rrggbb"): the kit's, with the accessibility
/// settings applied ([`aoskit::theme::Theme`]), then any other key the theme has.
fn colors() -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let theme = PathBuf::from(home).join(".config/agent-os/theme/colors.toml");
    let kit = aoskit::theme::Theme::load().named();
    let mut c: Vec<(String, String)> = kit
        .iter()
        .map(|(k, v)| ((*k).into(), format!("#{v:06x}")))
        .collect();
    c.extend(
        fs::read_to_string(theme)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter_map(|(k, v)| {
                let (k, v) = (k.trim(), v.trim().trim_matches('"'));
                (v.starts_with('#') && !kit.iter().any(|x| x.0 == k)).then(|| (k.into(), v.into()))
            }),
    );
    c
}

/// The home-screen icon in the theme's colours: the tablet from the top bar,
/// its screen lit. A 180 px PNG, stored without compression (it is 98 KB).
fn icon() -> Vec<u8> {
    const W: usize = 180;
    let rgb = |name: &str, or: u32| {
        let v = u32::from_str_radix(&rgb(name, or)[1..], 16).unwrap_or(or);
        v.to_be_bytes()[1..].to_vec()
    };
    let (bg, edge, lit) = (
        rgb("dark_background", 0x13141c),
        rgb("bright_foreground", 0xc0caf5),
        rgb("accent", 0x8a93ff),
    );
    let inside = |x: usize, y: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)| {
        (x0..x1).contains(&x) && (y0..y1).contains(&y)
    };
    let mut raw = Vec::with_capacity(W * (3 * W + 1));
    for y in 0..W {
        raw.push(0);
        for x in 0..W {
            raw.extend(if inside(x, y, (64, 51, 116, 123)) {
                &lit
            } else if inside(x, y, (51, 38, 129, 142)) && !inside(x, y, (57, 44, 123, 136)) {
                &edge
            } else {
                &bg
            });
        }
    }
    // zlib with stored deflate blocks.
    let mut z = vec![0x78, 1];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        let n = b.len() as u16;
        z.push((i + 1 == blocks.len()) as u8);
        z.extend(n.to_le_bytes().into_iter().chain((!n).to_le_bytes()));
        z.extend(*b);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| {
        ((a + x as u32) % 65521, (b + a + x as u32) % 65521)
    });
    z.extend(((b << 16) | a).to_be_bytes());
    let chunk = |png: &mut Vec<u8>, t: &[u8], d: &[u8]| {
        png.extend((d.len() as u32).to_be_bytes());
        let crc = !t.iter().chain(d).fold(!0u32, |mut c, &x| {
            c ^= x as u32;
            for _ in 0..8 {
                c = (c >> 1) ^ (0xedb88320 & (c & 1).wrapping_neg());
            }
            c
        });
        png.extend(t.iter().chain(d));
        png.extend(crc.to_be_bytes());
    };
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let hdr: Vec<u8> = [(W as u32).to_be_bytes(), (W as u32).to_be_bytes()]
        .concat()
        .into_iter()
        .chain([8, 2, 0, 0, 0])
        .collect();
    chunk(&mut png, b"IHDR", &hdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// The theme's colours as CSS variables, and the accessibility settings: `--zoom`
/// (text size) and `--still:1` (reduced motion).
fn vars() -> String {
    let a = aoskit::a11y::A11y::load();
    colors()
        .iter()
        .map(|(k, v)| format!("--{k}:{v};"))
        .chain((a.text != 1.0).then(|| format!("--zoom:{};", a.text)))
        .chain(a.still.then(|| "--still:1;".into()))
        .collect()
}

/// A page with the theme's colours filled in.
fn theme(html: &str) -> String {
    html.replace("/*THEME*/", &vars())
        .replace("/*BG*/", &rgb("background", 0x0b0c11))
}

/// The shell page, with the theme's colours and the enabled tabs filled in.
fn page(on: &[usize]) -> String {
    let tabs: Vec<String> = on
        .iter()
        .map(|&m| format!("\"{}\"", MODULES[m].0))
        .collect();
    theme(include_str!("../web/index.html")).replace("/*TABS*/", &tabs.join(","))
}

/// Read WebSocket frames from the client's buffer; false closes it.
fn ws(c: &mut Client, mut md: Option<&mut Box<dyn Module>>) -> bool {
    loop {
        let b = &c.buf;
        if b.len() < 2 {
            return true;
        }
        let (op, masked) = (b[0] & 15, b[1] & 128 != 0);
        let (mut n, mut h) = ((b[1] & 127) as usize, 2);
        if n == 126 {
            if b.len() < 4 {
                return true;
            }
            (n, h) = (u16::from_be_bytes([b[2], b[3]]) as usize, 4);
        }
        // No 64-bit lengths: nothing the page sends is that long.
        if !masked || b[1] & 127 == 127 || n > 65535 {
            return false;
        }
        if b.len() < h + 4 + n {
            return true;
        }
        let mask = [b[h], b[h + 1], b[h + 2], b[h + 3]];
        let p: Vec<u8> = b[h + 4..h + 4 + n]
            .iter()
            .zip(mask.iter().cycle())
            .map(|(x, k)| x ^ k)
            .collect();
        c.buf.drain(..h + 4 + n);
        match op {
            8 => return false,
            9 if c.s.write_all(&frame(0x8a, &p)).is_err() => return false,
            1 | 2 => {
                if let Some(m) = md.as_mut() {
                    m.msg(&p);
                }
            }
            _ => {}
        }
    }
}

fn frame(head: u8, p: &[u8]) -> Vec<u8> {
    let mut f = vec![head];
    match p.len() {
        n @ ..126 => f.push(n as u8),
        n @ ..65536 => {
            f.push(126);
            f.extend((n as u16).to_be_bytes());
        }
        n => {
            f.push(127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(p);
    f
}

/// Private, link-local and loopback peers only: the companion is LAN-only.
fn lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or_else(
            || a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
            |a| lan(a.into()),
        ),
    }
}

/// systemd's socket (fd 3) when socket-activated, else bind the port ourselves.
fn listener() -> io::Result<(TcpListener, bool)> {
    if std::env::var("LISTEN_FDS").as_deref() == Ok("1") {
        use std::os::fd::FromRawFd;
        // SAFETY: with LISTEN_FDS=1 systemd hands us exactly one listening
        // socket as fd 3 (sd_listen_fds(3)), and nothing else owns it.
        #[allow(unsafe_code)]
        return Ok((unsafe { TcpListener::from_raw_fd(3) }, true));
    }
    Ok((TcpListener::bind(("::", companion::PORT))?, false))
}

/// Modules switched on in `~/.config/aospad/config` (`mixer = on`).
fn enabled() -> Vec<usize> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let cfg = fs::read_to_string(home.join(".config/aospad/config")).unwrap_or_default();
    let on: Vec<&str> = cfg
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(_, v)| matches!(v.trim(), "on" | "true" | "yes" | "1"))
        .map(|(k, _)| k.trim())
        .collect();
    // A tab of an opt-in module shows only where that module is installed;
    // the setup's only until it is finished.
    let has = |m: &str| match m {
        "setup" => aosset::welcome::open(),
        _ => NEEDS
            .iter()
            .find(|n| n.0 == m)
            .is_none_or(|n| home.join(".local/bin").join(n.1).exists()),
    };
    (0..MODULES.len())
        .filter(|&m| on.contains(&MODULES[m].0) && has(MODULES[m].0))
        .collect()
}

/// Tabs of opt-in modules, and the program each module installs.
const NEEDS: [(&str, &str); 3] = [
    ("music", "aosmusic"),
    ("airdrop", "aosdrop"),
    ("cast", "aoscast"),
];

/// A JSON string literal.
pub fn js(s: &str) -> String {
    let mut o = String::from('"');
    for ch in s.chars() {
        match ch {
            '"' | '\\' => o.extend(['\\', ch]),
            c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

pub fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
}

fn sha1(m: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut d = m.to_vec();
    d.push(0x80);
    while d.len() % 64 != 56 {
        d.push(0);
    }
    d.extend((m.len() as u64 * 8).to_be_bytes());
    for blk in d.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..80 {
            w[i] = if i < 16 {
                u32::from_be_bytes([blk[4 * i], blk[4 * i + 1], blk[4 * i + 2], blk[4 * i + 3]])
            } else {
                (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
            };
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.into_iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5a827999),
                1 => (b ^ c ^ d, 0x6ed9eba1),
                2 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut o = [0; 20];
    for (o, x) in o.chunks_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    o
}

fn b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = u32::from_be_bytes([0, c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)]);
            (0..4).map(move |i| {
                if i <= c.len() {
                    A[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn handshake() {
        let k = "dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
        assert_eq!(
            super::b64(&super::sha1(k.as_bytes())),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert_eq!(super::b64(&super::sha1(&[b'a'; 119])).len(), 28);
    }

    #[test]
    fn device_name() {
        assert_eq!(
            super::query_name("x=1&n=Android%20tablet"),
            "Android tablet"
        );
        assert_eq!(super::query_name("n=a%0Ab+c%"), "ab c");
        assert_eq!(super::query_name(""), "A device");
    }
}
