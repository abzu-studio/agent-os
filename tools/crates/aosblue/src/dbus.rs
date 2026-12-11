//! A minimal D-Bus client for the system and session buses: just enough
//! for BlueZ and MPRIS.
//!
//! Sync, std `UnixStream`, no unsafe, little-endian only (every message on
//! x86 and ARM Linux). It parses any signature into [`Val`], writes the few
//! argument types its users send ([`Arg`]), and can serve method calls and
//! emit signals (the pairing agent, aoslive's notification server). The socket is non-blocking after `Hello`, so its fd
//! fits a `poll(2)` loop; [`Bus::read`] drains whatever has arrived.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

pub const CALL: u8 = 1;
pub const RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    U8(u8),
    Bool(bool),
    Int(i64),
    UInt(u64),
    F64(f64),
    Str(String),
    Arr(Vec<Val>),
    /// A struct or a dict entry.
    Tup(Vec<Val>),
    Var(Box<Val>),
}

impl Val {
    /// Look through variants.
    pub fn get(&self) -> &Val {
        match self {
            Val::Var(v) => v.get(),
            v => v,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self.get() {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self.get() {
            Val::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i64> {
        match *self.get() {
            Val::U8(v) => Some(v.into()),
            Val::Int(v) => Some(v),
            Val::UInt(v) => Some(v as i64),
            _ => None,
        }
    }
    pub fn arr(&self) -> &[Val] {
        match self.get() {
            Val::Arr(a) | Val::Tup(a) => a,
            _ => &[],
        }
    }
    /// The (key, value) pairs of a dict.
    pub fn dict(&self) -> impl Iterator<Item = (&str, &Val)> {
        self.arr().iter().filter_map(|e| match e.arr() {
            [k, v] => Some((k.str()?, v)),
            _ => None,
        })
    }
}

/// An argument to send.
pub enum Arg<'a> {
    Str(&'a str),
    Path(&'a str),
    U32(u32),
    Bool(bool),
    /// An array of strings (`as`).
    Strs(&'a [&'a str]),
    /// A boolean in a variant, for `Properties.Set`.
    VarBool(bool),
    I32(i32),
    /// An empty `a{sv}` (a notification's hints).
    NoDict,
}

#[derive(Debug, Default)]
pub struct Msg {
    pub kind: u8,
    pub serial: u32,
    pub reply: u32,
    pub path: String,
    pub iface: String,
    pub member: String,
    pub error: String,
    pub sender: String,
    pub body: Vec<Val>,
}

impl Msg {
    pub fn arg(&self, i: usize) -> &Val {
        static NONE: Val = Val::Arr(Vec::new());
        self.body.get(i).unwrap_or(&NONE)
    }
}

pub struct Bus {
    s: UnixStream,
    buf: Vec<u8>,
    serial: u32,
    /// Messages read while waiting for a reply.
    held: Vec<Msg>,
    /// Calls may start the service they name (D-Bus activation). Off for a
    /// watcher such as the bar, which must not wake a daemon by looking.
    pub start: bool,
}

impl AsFd for Bus {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.s.as_fd()
    }
}

impl Bus {
    pub fn system() -> io::Result<Bus> {
        Bus::open(
            "DBUS_SYSTEM_BUS_ADDRESS",
            "/run/dbus/system_bus_socket".into(),
        )
    }

    /// The user's session bus (MPRIS players live there).
    pub fn session() -> io::Result<Bus> {
        let uid = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self")?);
        Bus::open("DBUS_SESSION_BUS_ADDRESS", format!("/run/user/{uid}/bus"))
    }

    fn open(env: &str, default: String) -> io::Result<Bus> {
        let addr = std::env::var(env).unwrap_or_default();
        let path = addr
            .strip_prefix("unix:path=")
            .map_or(default.as_str(), |p| p.split(',').next().unwrap_or(p));
        let mut s = UnixStream::connect(path)?;
        let uid = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self")?);
        let hex: String = uid
            .to_string()
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect();
        s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
        let mut line = Vec::new();
        let mut b = [0u8];
        while !line.ends_with(b"\r\n") {
            s.read_exact(&mut b)?;
            line.push(b[0]);
        }
        if !line.starts_with(b"OK") {
            return Err(io::Error::other("D-Bus authentication refused"));
        }
        s.write_all(b"BEGIN\r\n")?;
        let mut bus = Bus {
            s,
            buf: Vec::new(),
            serial: 0,
            held: Vec::new(),
            start: true,
        };
        let hello = bus.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
            &[],
        )?;
        bus.wait(hello)?;
        bus.s.set_nonblocking(true)?;
        Ok(bus)
    }

    /// Send a method call; its reply arrives later through `read` (or `wait`).
    pub fn call(
        &mut self,
        dest: &str,
        path: &str,
        iface: &str,
        member: &str,
        args: &[Arg],
    ) -> io::Result<u32> {
        self.send(
            CALL,
            &[(1, path), (2, iface), (3, member), (6, dest)],
            0,
            args,
        )
    }

    pub fn reply(&mut self, to: &Msg, args: &[Arg]) -> io::Result<u32> {
        self.send(RETURN, &[(6, &to.sender)], to.serial, args)
    }

    pub fn signal(
        &mut self,
        path: &str,
        iface: &str,
        member: &str,
        args: &[Arg],
    ) -> io::Result<u32> {
        self.send(SIGNAL, &[(1, path), (2, iface), (3, member)], 0, args)
    }

    pub fn error(&mut self, to: &Msg, name: &str) -> io::Result<u32> {
        self.send(ERROR, &[(4, name), (6, &to.sender)], to.serial, &[])
    }

    /// `org.freedesktop.DBus.AddMatch`, without waiting for the reply.
    pub fn watch(&mut self, rule: &str) -> io::Result<u32> {
        self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            &[Arg::Str(rule)],
        )
    }

    /// `org.freedesktop.DBus.RemoveMatch`, without waiting for the reply.
    pub fn unwatch(&mut self, rule: &str) -> io::Result<u32> {
        self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RemoveMatch",
            &[Arg::Str(rule)],
        )
    }

    fn send(
        &mut self,
        kind: u8,
        fields: &[(u8, &str)],
        reply: u32,
        args: &[Arg],
    ) -> io::Result<u32> {
        let (mut body, mut sig) = (W::default(), String::new());
        for a in args {
            match *a {
                Arg::Str(s) => body.str(s),
                Arg::Path(s) => body.str(s),
                Arg::U32(v) => body.u32(v),
                Arg::Bool(v) => body.u32(v.into()),
                Arg::Strs(v) => {
                    body.u32(0);
                    let at = body.0.len();
                    v.iter().for_each(|s| body.str(s));
                    let n = (body.0.len() - at) as u32;
                    body.0[at - 4..at].copy_from_slice(&n.to_le_bytes());
                }
                Arg::VarBool(v) => {
                    body.sig("b");
                    body.u32(v.into());
                }
                Arg::I32(v) => body.u32(v as u32),
                Arg::NoDict => {
                    body.u32(0);
                    body.pad(8);
                }
            }
            sig.push_str(match a {
                Arg::Str(_) => "s",
                Arg::Path(_) => "o",
                Arg::U32(_) => "u",
                Arg::Bool(_) => "b",
                Arg::Strs(_) => "as",
                Arg::VarBool(_) => "v",
                Arg::I32(_) => "i",
                Arg::NoDict => "a{sv}",
            });
        }
        self.serial += 1;
        let mut m = W::default();
        // Flag 2: NO_AUTO_START.
        let flags = if kind == CALL && !self.start { 2 } else { 0 };
        m.0.extend_from_slice(&[b'l', kind, flags, 1]);
        m.u32(body.0.len() as u32);
        m.u32(self.serial);
        let mut f = W::default();
        for &(code, v) in fields {
            f.field(code, if code == 1 { "o" } else { "s" });
            f.str(v);
        }
        if reply != 0 {
            f.field(5, "u");
            f.u32(reply);
        }
        if !sig.is_empty() {
            f.field(8, "g");
            f.sig(&sig);
        }
        // The fields array starts at offset 16, already 8-aligned, so its
        // padding computed from 0 is the same.
        m.u32(f.0.len() as u32);
        m.0.extend_from_slice(&f.0);
        m.pad(8);
        m.0.extend_from_slice(&body.0);
        self.s.write_all(&m.0)?;
        Ok(self.serial)
    }

    /// Block until the reply to `serial` (holding other messages for `read`),
    /// at most 25 s (D-Bus's own reply timeout): a stuck service must not freeze
    /// the caller.
    pub fn wait(&mut self, serial: u32) -> io::Result<Msg> {
        let nb = self.s.set_nonblocking(false);
        self.s
            .set_read_timeout(Some(std::time::Duration::from_secs(25)))?;
        let r = loop {
            match self.next(true) {
                Ok(Some(m)) if m.reply == serial && matches!(m.kind, RETURN | ERROR) => {
                    break Ok(m);
                }
                Ok(Some(m)) => self.held.push(m),
                Ok(None) => {}
                Err(e) => break Err(e),
            }
        };
        self.s.set_read_timeout(None)?;
        if nb.is_ok() {
            self.s.set_nonblocking(true)?;
        }
        r
    }

    /// Every message that has arrived. Err when the bus hung up.
    pub fn read(&mut self) -> io::Result<Vec<Msg>> {
        let mut out = std::mem::take(&mut self.held);
        while let Some(m) = self.next(false)? {
            out.push(m);
        }
        Ok(out)
    }

    /// Parse one buffered message, reading more from the socket if needed.
    fn next(&mut self, block: bool) -> io::Result<Option<Msg>> {
        loop {
            if self.buf.len() >= 16 {
                let u =
                    |i: usize| u32::from_le_bytes(self.buf[i..i + 4].try_into().unwrap()) as usize;
                let total = (16 + u(12)).next_multiple_of(8) + u(4);
                if self.buf.len() >= total {
                    let raw: Vec<u8> = self.buf.drain(..total).collect();
                    // Skip anything unparsable (or big-endian) rather than stall.
                    match parse(&raw) {
                        Some(m) => return Ok(Some(m)),
                        None => continue,
                    }
                }
            }
            let mut b = [0u8; 8192];
            match self.s.read(&mut b) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && !block => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn pad(&mut self, n: usize) {
        self.0.resize(self.0.len().next_multiple_of(n), 0);
    }
    fn u32(&mut self, v: u32) {
        self.pad(4);
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
    }
    /// A header field's code and its variant signature.
    fn field(&mut self, code: u8, t: &str) {
        self.pad(8);
        self.0.push(code);
        self.sig(t);
    }
    fn sig(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
    }
}

fn parse(raw: &[u8]) -> Option<Msg> {
    if raw[0] != b'l' {
        return None;
    }
    let mut r = R { b: raw, p: 12 };
    let mut m = Msg {
        kind: raw[1],
        serial: u32::from_le_bytes(raw[8..12].try_into().ok()?),
        ..Msg::default()
    };
    let mut sig = String::new();
    for f in r.val(b"a(yv)", &mut 0)?.arr() {
        let [Val::U8(code), v] = f.arr() else {
            continue;
        };
        match (code, v.get()) {
            (1, Val::Str(s)) => m.path = s.clone(),
            (2, Val::Str(s)) => m.iface = s.clone(),
            (3, Val::Str(s)) => m.member = s.clone(),
            (4, Val::Str(s)) => m.error = s.clone(),
            (5, v) => m.reply = v.int()? as u32,
            (7, Val::Str(s)) => m.sender = s.clone(),
            (8, Val::Str(s)) => sig = s.clone(),
            _ => {}
        }
    }
    r.align(8);
    // Body offsets are relative to its start, which is 8-aligned anyway.
    let mut r = R {
        b: &raw[r.p..],
        p: 0,
    };
    let (sig, mut i) = (sig.as_bytes(), 0);
    while i < sig.len() {
        m.body.push(r.val(sig, &mut i)?);
    }
    Some(m)
}

fn align_of(c: u8) -> usize {
    match c {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// Index just past the single complete type starting at `sig[i]`.
fn skip(sig: &[u8], i: usize) -> usize {
    match sig.get(i) {
        Some(b'a') => skip(sig, i + 1),
        Some(&open @ (b'(' | b'{')) => {
            let close = if open == b'(' { b')' } else { b'}' };
            let mut j = i + 1;
            while sig.get(j).is_some_and(|&c| c != close) {
                j = skip(sig, j);
            }
            j + 1
        }
        _ => i + 1,
    }
}

struct R<'a> {
    b: &'a [u8],
    p: usize,
}

impl R<'_> {
    fn align(&mut self, n: usize) {
        self.p = self.p.next_multiple_of(n);
    }
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.p..self.p + n)?;
        self.p += n;
        Some(s)
    }
    fn n<const K: usize>(&mut self) -> Option<[u8; K]> {
        self.align(K);
        self.take(K)?.try_into().ok()
    }
    fn text(&mut self, len: usize) -> Option<Val> {
        let s = String::from_utf8_lossy(self.take(len)?).into_owned();
        self.take(1)?;
        Some(Val::Str(s))
    }

    /// Read the single complete type at `sig[*i]`, advancing `i` past it.
    fn val(&mut self, sig: &[u8], i: &mut usize) -> Option<Val> {
        let c = *sig.get(*i)?;
        *i += 1;
        Some(match c {
            b'y' => Val::U8(self.take(1)?[0]),
            b'b' => Val::Bool(u32::from_le_bytes(self.n()?) != 0),
            b'n' => Val::Int(i16::from_le_bytes(self.n()?).into()),
            b'q' => Val::UInt(u16::from_le_bytes(self.n()?).into()),
            b'i' => Val::Int(i32::from_le_bytes(self.n()?).into()),
            b'u' | b'h' => Val::UInt(u32::from_le_bytes(self.n()?).into()),
            b'x' => Val::Int(i64::from_le_bytes(self.n()?)),
            b't' => Val::UInt(u64::from_le_bytes(self.n()?)),
            b'd' => Val::F64(f64::from_le_bytes(self.n()?)),
            b's' | b'o' => {
                let len = u32::from_le_bytes(self.n()?) as usize;
                self.text(len)?
            }
            b'g' => {
                let len = self.take(1)?[0] as usize;
                self.text(len)?
            }
            b'v' => {
                let Val::Str(s) = self.val(b"g", &mut 0)? else {
                    return None;
                };
                Val::Var(Box::new(self.val(s.as_bytes(), &mut 0)?))
            }
            b'a' => {
                let len = u32::from_le_bytes(self.n()?) as usize;
                let e = *i;
                *i = skip(sig, e);
                self.align(align_of(*sig.get(e)?));
                let end = self.p + len;
                let mut v = Vec::new();
                while self.p < end {
                    v.push(self.val(sig, &mut e.clone())?);
                }
                Val::Arr(v)
            }
            b'(' | b'{' => {
                self.align(8);
                let mut v = Vec::new();
                while !matches!(sig.get(*i), Some(b')' | b'}') | None) {
                    v.push(self.val(sig, i)?);
                }
                *i += 1;
                Val::Tup(v)
            }
            _ => return None,
        })
    }
}
