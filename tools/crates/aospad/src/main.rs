//! `aospad`: the Agent OS companion app, a web app served on the LAN for any
//! phone, tablet or browser.
//!
//! systemd holds the port (`aospad.socket`) and starts this on the first
//! connection; it exits after a minute without clients. Single-threaded: it
//! blocks in poll(2) on the listener and the clients. Every page and the
//! WebSocket live under `/<token>/`, so the URL is the pairing: open it once
//! in a phone or tablet browser and add it to the home screen.
//!
//! Each tab is a module, switched on in `~/.config/aospad/config`. A module
//! starts when the first client opens its tab and stops when the last leaves,
//! so disabled or unopened tabs cost nothing.

mod activity;
mod blue;
mod clip;
mod desktop;
mod drop;
mod mixer;
mod music;
mod palette;
mod settings;
mod snap;
mod task;
mod voice;

use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

pub const PORT: u16 = 7700;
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
const MODULES: [(&str, Open, &str); 12] = [
    ("mixer", mixer::open, include_str!("../web/mixer.js")),
    ("task", task::open, include_str!("../web/task.js")),
    ("bluetooth", blue::open, include_str!("../web/bluetooth.js")),
    ("voice", voice::open, include_str!("../web/voice.js")),
    ("desktop", desktop::open, include_str!("../web/desktop.js")),
    ("music", music::open, include_str!("../web/music.js")),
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
];

struct Client {
    s: TcpStream,
    buf: Vec<u8>,
    /// The module whose WebSocket this is; None while still HTTP.
    m: Option<usize>,
    born: Instant,
}

fn main() -> ExitCode {
    let r = match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("url") => token().map(|t| println!("http://{}:{PORT}/{t}/", lan_ip())),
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
    let token = token()?;
    let on = enabled();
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
                        None => http(c, &token, &on, &mut live).unwrap_or(false),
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
    token: &str,
    on: &[usize],
    live: &mut [Option<Box<dyn Module>>],
) -> io::Result<bool> {
    let Some(end) = c.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(c.buf.len() < 8192);
    };
    let req = String::from_utf8_lossy(&c.buf[..end]).into_owned();
    let path = req.split(' ').nth(1).unwrap_or_default();
    // The token, forgiving case (typed on a keyboard that capitalises), compared in
    // constant time so the reply's timing tells a guesser nothing.
    let p = path.strip_prefix('/').unwrap_or_default();
    let after = p
        .get(..token.len())
        .filter(|t| {
            t.bytes().zip(token.bytes()).fold(0, |d, (a, b)| {
                d | (a.to_ascii_lowercase() ^ b.to_ascii_lowercase())
            }) == 0
        })
        .map(|_| &p[token.len()..]);
    if after == Some("") {
        c.s.write_all(format!("HTTP/1.1 301 Moved Permanently\r\nLocation: /{token}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())?;
        return Ok(false);
    }
    let rest = after.and_then(|p| p.strip_prefix('/'));
    let module = |n: &str| on.iter().copied().find(|&m| MODULES[m].0 == n);
    let (kind, body) = match rest {
        Some("") => ("text/html; charset=utf-8", page(on).into()),
        Some("manifest.json") => ("application/manifest+json", MANIFEST.into()),
        Some("icon.png") => ("image/png", icon()),
        // The desktop's monospace (ttf-jetbrains-mono-nerd), so the companion app matches it.
        Some("mono.ttf")
            if let Ok(f) = fs::read("/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Medium.ttf") =>
        {
            c.s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: font/ttf\r\nContent-Length: {}\r\nCache-Control: max-age=31536000\r\nConnection: close\r\n\r\n", f.len()).as_bytes())?;
            c.s.write_all(&f)?;
            return Ok(false);
        }
        Some(r) if let Some(m) = r.strip_prefix("ws/").and_then(module) => {
            let key = req.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| v.trim())
            });
            let Some(key) = key else { return Ok(false) };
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
        Some(r) if let Some(m) = r.strip_suffix(".js").and_then(module) => {
            ("text/javascript; charset=utf-8", MODULES[m].2.into())
        }
        _ => {
            eprintln!("aospad: not found: {path}");
            ("text/plain", "not here\n".into())
        }
    };
    let body: Vec<u8> = body;
    let status = if kind == "text/plain" {
        "404 Not Found"
    } else {
        "200 OK"
    };
    c.s.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n", body.len()).as_bytes())?;
    c.s.write_all(&body)?;
    Ok(false)
}

const MANIFEST: &str = r#"{"name":"Agent OS","short_name":"Agent OS","display":"standalone","orientation":"any","icons":[{"src":"icon.png","sizes":"180x180","type":"image/png"}]}"#;

/// The theme's colours, as (name, "#rrggbb").
fn colors() -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let theme = PathBuf::from(home).join(".config/agent-os/theme/colors.toml");
    fs::read_to_string(theme)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter_map(|(k, v)| {
            let v = v.trim().trim_matches('"');
            v.starts_with('#').then(|| (k.trim().into(), v.into()))
        })
        .collect()
}

/// The home-screen icon in the theme's colours: the tablet from the top bar,
/// its screen lit. A 180 px PNG, stored without compression (it is 98 KB).
fn icon() -> Vec<u8> {
    const W: usize = 180;
    let all = colors();
    let rgb = |name: &str, or: u32| {
        let v = all
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| u32::from_str_radix(&v[1..], 16).ok());
        v.unwrap_or(or).to_be_bytes()[1..].to_vec()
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

/// The shell page, with the theme's colours and the enabled tabs filled in.
fn page(on: &[usize]) -> String {
    let css: String = colors()
        .iter()
        .map(|(k, v)| format!("--{k}:{v};"))
        .collect();
    let tabs: Vec<String> = on
        .iter()
        .map(|&m| format!("\"{}\"", MODULES[m].0))
        .collect();
    include_str!("../web/index.html")
        .replace("/*THEME*/", &css)
        .replace("/*TABS*/", &tabs.join(","))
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

/// The address the companion app reaches this machine on (a UDP connect sends nothing).
fn lan_ip() -> IpAddr {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and(s.local_addr()))
        .map_or([127, 0, 0, 1].into(), |a| a.ip())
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
    Ok((TcpListener::bind(("::", PORT))?, false))
}

/// The pairing token: 128 random bits, made on first run, kept private.
fn token() -> io::Result<String> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let p = home.join(".local/state/aospad/token");
    if let Ok(t) = fs::read_to_string(&p)
        && t.trim().len() == 32
    {
        return Ok(t.trim().into());
    }
    let mut b = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
    fs::create_dir_all(home.join(".local/state/aospad"))?;
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&p)?
        .write_all(t.as_bytes())?;
    Ok(t)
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
    // A tab of an opt-in module shows only where that module is installed.
    let has = |m: &str| {
        NEEDS
            .iter()
            .find(|n| n.0 == m)
            .is_none_or(|n| home.join(".local/bin").join(n.1).exists())
    };
    (0..MODULES.len())
        .filter(|&m| on.contains(&MODULES[m].0) && has(MODULES[m].0))
        .collect()
}

/// Tabs of opt-in modules, and the program each module installs.
const NEEDS: [(&str, &str); 2] = [("music", "aosmusic"), ("airdrop", "aosdrop")];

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
}
