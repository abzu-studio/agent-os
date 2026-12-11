//! `aosdrop`: AirDrop for Agent OS. Send files to iPhones, iPads and Macs
//! nearby, and receive from them, with no app on the Apple side.
//!
//! Apple's radio link (AWDL) and the AirDrop protocol are Owly's (`owly`):
//! its radio service lends the Wi-Fi card out over D-Bus, and its CLI speaks
//! AirDrop as JSON Lines. This is the glue around it: one small daemon that
//! holds the radio only while it is needed (visible for a while, or
//! sending), asks before each incoming transfer (a notification with Accept
//! and Decline, or the companion app), and shows a device picker (aospal).
//!
//! systemd holds `$XDG_RUNTIME_DIR/aosdrop.sock` (`aosdrop.socket`) and
//! starts the daemon on the first command; it exits half a minute after the
//! radio is given back and nobody is watching. Single-threaded: poll(2) over
//! the socket, the clients, Owly's pipes and the session bus.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aosblue::dbus::{Arg, Bus, RETURN, SIGNAL, Val};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};

const HELP: &str = "\
usage: aosdrop [on [MINUTES] | off | toggle | send FILE... | send --url URL... | status]

AirDrop with iPhones, iPads and Macs nearby (their AirDrop set to Everyone).
  on [MINUTES]   be visible and receive, for 10 minutes by default
  off            stop receiving now
  toggle         on for 10 minutes, or off
  send FILE...   pick a device nearby and send to it (--url sends links)
  status         print the state as JSON
";

/// How long `on` stays visible unless told otherwise, as an iPhone's
/// \"Everyone for 10 Minutes\".
const VISIBLE: u64 = 600;
/// A `browse` command keeps the radio browsing this long.
const BROWSE: Duration = Duration::from_secs(30);
/// Owly 0.5.0's receiver prompt (it has no JSON interface yet).
const PROMPT: &str = "accept? [y/N] ";
/// Quiet this long with the radio given back, and the daemon exits.
const IDLE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let mut a = std::env::args().skip(1);
    let r = match a.next().as_deref() {
        None | Some("serve") => serve(),
        Some("on") => {
            let m: u64 = a
                .next()
                .and_then(|m| m.parse().ok())
                .unwrap_or(VISIBLE / 60);
            cmd(&format!("on {}", m * 60)).map(drop)
        }
        Some(c @ ("off" | "toggle")) => cmd(c).map(drop),
        Some(c @ ("accept" | "decline")) => {
            cmd(&format!("{c} {}", a.next().unwrap_or_default())).map(drop)
        }
        Some("status") => cmd("state").map(|s| print!("{s}")),
        Some("send") => send(a.collect()),
        Some(_) => {
            print!("{HELP}");
            Ok(())
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("aosdrop: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
}

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// ---- the client side ----

/// One command to the daemon (started by its socket); its answer, the state.
fn cmd(c: &str) -> io::Result<String> {
    let mut s = UnixStream::connect(runtime().join("aosdrop.sock"))?;
    writeln!(s, "{c}")?;
    let mut o = String::new();
    s.read_to_string(&mut o)?;
    Ok(o)
}

/// `send`: browse, show the picker, then send to the device picked.
fn send(args: Vec<String>) -> io::Result<()> {
    let url = args.first().is_some_and(|a| a == "--url");
    let what: Vec<String> = if url {
        args[1..].to_vec()
    } else {
        args.iter()
            .map(|f| fs::canonicalize(f).map(|p| p.display().to_string()))
            .collect::<io::Result<_>>()?
    };
    if what.is_empty() {
        return Err(io::Error::other("nothing to send (see aosdrop --help)"));
    }
    let mut watch = UnixStream::connect(runtime().join("aosdrop.sock"))?;
    writeln!(watch, "watch")?;
    cmd("browse")?;
    let title = match what.as_slice() {
        [one] => format!("AirDrop {}", one.rsplit('/').next().unwrap_or(one)),
        many => format!("AirDrop {} items", many.len()),
    };
    let mut pick = Command::new("aospal")
        .args([
            "--pick",
            &title,
            "Looking for iPhones, iPads and Macs set to Everyone…",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (mut to_pick, mut out) = (pick.stdin.take(), pick.stdout.take().expect("piped"));
    let mut lines = BufReader::new(watch.try_clone()?);
    let mut shown: Vec<String> = Vec::new();
    let mut asked = Instant::now();
    let mut chosen = String::new();
    loop {
        let (w, p) = {
            let mut fds = [
                PollFd::new(&watch, PollFlags::IN),
                PollFd::new(&out, PollFlags::IN),
            ];
            let ts = Timespec {
                tv_sec: 5,
                tv_nsec: 0,
            };
            match poll(&mut fds, Some(&ts)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if p {
            out.read_to_string(&mut chosen)?;
            break;
        }
        if w {
            let mut l = String::new();
            if lines.read_line(&mut l)? == 0 {
                break;
            }
            let st: Value = serde_json::from_str(&l).unwrap_or_default();
            for p in st["peers"].as_array().into_iter().flatten() {
                let (id, name) = (
                    p["id"].as_str().unwrap_or(""),
                    p["name"].as_str().unwrap_or(""),
                );
                // One row per device (aosdrop keeps one id per name).
                if !id.is_empty() && !shown.iter().any(|s| s == name) {
                    shown.push(name.into());
                    if let Some(i) = &mut to_pick {
                        let _ = writeln!(i, "{id}\t{name}\t\tAirDrop");
                    }
                }
            }
        }
        if asked.elapsed() > Duration::from_secs(10) {
            asked = Instant::now();
            cmd("browse")?;
        }
    }
    drop(to_pick.take());
    let _ = pick.wait();
    let id = chosen.trim();
    if id.is_empty() {
        return Ok(());
    }
    let verb = if url { "url" } else { "send" };
    cmd(&format!("{verb} {id}\t{}", what.join("\t"))).map(drop)
}

// ---- the daemon ----

/// A running Owly command and what it has printed so far.
struct Proc {
    child: Child,
    out: fs::File,
    buf: Vec<u8>,
}

impl Proc {
    /// `merged`: stderr into the same pipe (Owly 0.5.0 prints its progress
    /// there, as text).
    fn spawn(args: &[&str], stdin: bool, merged: bool) -> io::Result<(Proc, Option<ChildStdin>)> {
        let mut c = Command::new("owly");
        c.args(args)
            .stdin(if stdin { Stdio::piped() } else { Stdio::null() });
        let pipe = if merged {
            let (r, w) = io::pipe()?;
            c.stdout(w.try_clone()?).stderr(w);
            Some(r)
        } else {
            c.stdout(Stdio::piped());
            None
        };
        let mut child = c.spawn()?;
        // The write end's parent copies go with `c`: EOF comes when Owly exits.
        drop(c);
        let out: OwnedFd = match pipe {
            Some(r) => r.into(),
            None => child.stdout.take().expect("piped").into(),
        };
        let (out, i) = (fs::File::from(out), child.stdin.take());
        Ok((
            Proc {
                child,
                out,
                buf: Vec::new(),
            },
            i,
        ))
    }

    /// Whole lines that have arrived; None once it has exited.
    fn lines(&mut self) -> Option<Vec<String>> {
        let mut b = [0; 8192];
        let n = self.out.read(&mut b).unwrap_or(0);
        self.buf.extend_from_slice(&b[..n]);
        let mut v = Vec::new();
        while let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
            let l: Vec<u8> = self.buf.drain(..=i).collect();
            v.push(String::from_utf8_lossy(&l).trim().to_string());
        }
        // Owly 0.5.0's receiver asks without a newline.
        if self.buf.ends_with(PROMPT.as_bytes()) {
            self.buf.clear();
            v.push(PROMPT.trim().into());
        }
        if n == 0 {
            let _ = self.child.wait();
            return None;
        }
        Some(v)
    }

    /// SIGTERM, so Owly runs its cleanup (the radio gives Wi-Fi back).
    fn term(&mut self) {
        if let Some(p) = Pid::from_raw(self.child.id() as i32) {
            let _ = kill_process(p, Signal::TERM);
        }
    }
}

/// An incoming transfer waiting for an answer.
struct Req {
    id: u64,
    sender: String,
    items: Vec<String>,
}

/// An outgoing transfer.
struct Out {
    to: String,
    name: String,
    what: Vec<String>,
    url: bool,
    proc: Option<Proc>,
    status: &'static str,
    done: Option<Instant>,
}

/// What a notification's action does.
#[derive(Clone)]
enum Act {
    Answer(u64),
    Open(String),
    Off,
}

struct Client {
    s: UnixStream,
    buf: Vec<u8>,
    watch: bool,
}

#[derive(Default)]
struct D {
    bus: Option<Bus>,
    radio: Option<Proc>,
    ready: bool,
    recv: Option<(Proc, ChildStdin)>,
    browse: Option<Proc>,
    outs: Vec<Out>,
    /// Visible (receiving) until this time, as seconds since the epoch.
    visible: u64,
    browse_until: Option<Instant>,
    peers: Vec<(String, String)>,
    reqs: Vec<Req>,
    /// Who sent a transfer, by Owly's transfer id.
    senders: Vec<(u64, String)>,
    /// Received, newest last: (when, from, path or link).
    recent: Vec<(u64, String, String)>,
    error: String,
    /// Notifications: (D-Bus serial of the Notify call, its id once known, what it does).
    notes: Vec<(u32, u32, Act)>,
    dirty: bool,
    /// Owly speaks JSON Lines (after 0.5.0); else its text is read.
    json: bool,
    /// Text mode: the request being printed, and the last request's id.
    asking: Option<Req>,
    last: u64,
}

fn history() -> PathBuf {
    home().join(".local/state/aosdrop/received")
}

impl D {
    fn state(&self) -> String {
        let peers: Vec<Value> = self
            .peers
            .iter()
            .map(|(i, n)| json!({"id": i, "name": n}))
            .collect();
        let reqs: Vec<Value> = self
            .reqs
            .iter()
            .map(|r| json!({"id": r.id, "sender": r.sender, "items": r.items}))
            .collect();
        let outs: Vec<Value> = self
            .outs
            .iter()
            .map(|o| json!({"to": o.name, "items": o.what.iter().map(|w| w.rsplit('/').next().unwrap_or(w)).collect::<Vec<_>>(), "status": o.status}))
            .collect();
        let recent: Vec<Value> = self
            .recent
            .iter()
            .rev()
            .map(|(t, f, p)| json!({"at": t, "from": f, "path": p}))
            .collect();
        let radio = match (&self.radio, self.ready) {
            (None, _) => "off",
            (Some(_), false) => "starting",
            (Some(_), true) => "on",
        };
        json!({
            "visible": if self.visible > now() { self.visible } else { 0 },
            "radio": radio,
            "browsing": self.browse_until.is_some(),
            "error": self.error,
            "peers": peers,
            "requests": reqs,
            "sends": outs,
            "recent": recent,
        })
        .to_string()
            + "\n"
    }

    fn notify(
        &mut self,
        summary: &str,
        body: &str,
        actions: &[(&str, &str)],
        act: Option<Act>,
        ms: i32,
    ) {
        let Some(bus) = &mut self.bus else { return };
        let a: Vec<&str> = actions.iter().flat_map(|(k, l)| [*k, *l]).collect();
        if let Ok(serial) = bus.call(
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            &[
                Arg::Str("AirDrop"),
                Arg::U32(0),
                Arg::Str("airdrop"),
                Arg::Str(summary),
                Arg::Str(body),
                Arg::Strs(&a),
                Arg::NoDict,
                Arg::I32(ms),
            ],
        ) && let Some(act) = act
        {
            self.notes.push((serial, 0, act));
            let n = self.notes.len();
            self.notes.drain(..n.saturating_sub(32));
        }
    }

    fn close_note(&mut self, f: impl Fn(&Act) -> bool) {
        let ids: Vec<u32> = self.notes.iter().filter(|n| f(&n.2)).map(|n| n.1).collect();
        self.notes.retain(|n| !f(&n.2));
        if let Some(bus) = &mut self.bus {
            for id in ids.into_iter().filter(|&i| i != 0) {
                let _ = bus.call(
                    "org.freedesktop.Notifications",
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "CloseNotification",
                    &[Arg::U32(id)],
                );
            }
        }
    }

    fn answer(&mut self, id: u64, yes: bool) {
        if !self.reqs.iter().any(|r| r.id == id) {
            return;
        }
        if let Some((_, i)) = &mut self.recv {
            let _ = if self.json {
                writeln!(i, "{}", json!({"id": id, "accept": yes}))
            } else {
                writeln!(i, "{}", if yes { "y" } else { "n" })
            };
        }
        self.reqs.retain(|r| r.id != id);
        self.close_note(|a| matches!(a, Act::Answer(r) if *r == id));
        self.dirty = true;
    }

    fn on(&mut self, secs: u64) {
        self.visible = now() + secs;
        self.error.clear();
        self.close_note(|a| matches!(a, Act::Off));
        let m = secs.div_ceil(60);
        self.notify(
            "AirDrop is on",
            &format!("Everyone nearby can send to this computer for {m} minutes."),
            &[("off", "Turn off")],
            Some(Act::Off),
            5000,
        );
        self.dirty = true;
    }

    fn off(&mut self) {
        self.visible = 0;
        self.close_note(|a| matches!(a, Act::Off));
        self.dirty = true;
    }

    /// A command from a client; true keeps the connection to watch.
    fn command(&mut self, l: &str) -> bool {
        let (k, v) = l.split_once(' ').unwrap_or((l, ""));
        match k {
            "watch" => return true,
            "on" => self.on(v.parse().unwrap_or(VISIBLE).clamp(60, 3600)),
            "off" => self.off(),
            "toggle" if self.visible > now() => self.off(),
            "toggle" => self.on(VISIBLE),
            "accept" | "decline" => {
                if let Ok(id) = v.parse() {
                    self.answer(id, k == "accept");
                }
            }
            "open" if self.recent.iter().any(|r| r.2 == v) => open(v),
            "browse" => {
                self.browse_until = Some(Instant::now() + BROWSE);
                self.error.clear();
                self.dirty = true;
            }
            "send" | "url" => {
                let mut p = v.split('\t');
                let to = p.next().unwrap_or_default().to_string();
                let what: Vec<String> = p.filter(|s| !s.is_empty()).map(String::from).collect();
                if to.is_empty() || what.is_empty() {
                    return false;
                }
                let name = self
                    .peers
                    .iter()
                    .find(|p| p.0 == to)
                    .map_or(to.clone(), |p| p.1.clone());
                self.outs.push(Out {
                    to,
                    name,
                    what,
                    url: k == "url",
                    proc: None,
                    status: "waiting",
                    done: None,
                });
                self.dirty = true;
            }
            _ => {}
        }
        false
    }

    /// One event from `owly receive --json`.
    fn received(&mut self, e: &Value) {
        let id = e["id"].as_u64().unwrap_or(0);
        let strs = |k: &str| -> Vec<String> {
            e[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        };
        let from = self
            .senders
            .iter()
            .find(|s| s.0 == id)
            .map_or_else(|| "A device nearby".into(), |s| s.1.clone());
        match e["event"].as_str() {
            Some("request") => {
                let sender = e["sender"]
                    .as_str()
                    .unwrap_or("A device nearby")
                    .to_string();
                let items = strs("items");
                let ms = e["timeout"].as_i64().unwrap_or(15) as i32 * 1000;
                self.notify(
                    &format!("{sender} wants to AirDrop"),
                    &items.join("\n"),
                    &[("accept", "Accept"), ("decline", "Decline")],
                    Some(Act::Answer(id)),
                    ms,
                );
                self.senders.push((id, sender.clone()));
                self.senders.drain(..self.senders.len().saturating_sub(16));
                self.reqs.push(Req { id, sender, items });
            }
            Some("withdrawn") => {
                self.reqs.retain(|r| r.id != id);
                self.close_note(|a| matches!(a, Act::Answer(r) if *r == id));
            }
            Some(k @ ("received" | "urls")) => {
                let got = strs(if k == "urls" { "urls" } else { "paths" });
                if let Some(first) = got.first() {
                    let names: Vec<&str> = got
                        .iter()
                        .map(|p| p.rsplit('/').next().unwrap_or(p))
                        .collect();
                    // One file or a link opens; several open their folder.
                    let open = match got.len() {
                        1 => first.clone(),
                        _ => first
                            .rsplit_once('/')
                            .map_or_else(|| first.clone(), |d| d.0.into()),
                    };
                    self.notify(
                        &format!("From {from}"),
                        &names.join("\n"),
                        &[("default", "Open")],
                        Some(Act::Open(open)),
                        8000,
                    );
                }
                let t = now();
                let mut h = String::new();
                for p in got {
                    h += &format!("{t}\t{from}\t{p}\n");
                    self.recent.push((t, from.clone(), p));
                }
                let n = self.recent.len();
                self.recent.drain(..n.saturating_sub(30));
                let _ = fs::create_dir_all(history().parent().expect("has a parent"));
                let _ = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(history())
                    .and_then(|mut f| f.write_all(h.as_bytes()));
            }
            Some("failed") => {
                let why = e["reason"].as_str().unwrap_or("it stopped");
                self.notify(&format!("AirDrop from {from} failed"), why, &[], None, 8000);
            }
            _ => return,
        }
        self.dirty = true;
    }

    /// Start and stop Owly's commands for what is wanted now.
    fn steer(&mut self) {
        let t = now();
        if self.visible != 0 && self.visible <= t {
            self.off();
        }
        if self.browse_until.is_some_and(|b| b <= Instant::now()) {
            self.browse_until = None;
            self.peers.clear();
            self.dirty = true;
        }
        self.outs
            .retain(|o| o.done.is_none_or(|d| d.elapsed() < Duration::from_secs(8)));
        let sending = self.outs.iter().any(|o| o.done.is_none());
        let want = self.visible > t || self.browse_until.is_some() || sending;
        match (&mut self.radio, want) {
            (None, true) => {
                self.json = json_cli();
                match Proc::spawn(&self.flags(&["radio", "up"]), false, !self.json) {
                    Ok((p, _)) => {
                        self.radio = Some(p);
                        self.dirty = true;
                    }
                    Err(e) => self.fail(&format!("owly isn't installed or won't start: {e}")),
                }
            }
            (Some(r), false) => r.term(),
            _ => {}
        }
        let ready = self.radio.is_some() && self.ready;
        // Receiving: Owly's receiver stops when its input closes.
        if ready && self.visible > t && self.recv.is_none() {
            let dir = home().join("Downloads");
            let _ = fs::create_dir_all(&dir);
            let d = dir.display().to_string();
            let a = self.flags(&["receive", "--dir", &d]);
            if let Ok((p, Some(i))) = Proc::spawn(&a, true, !self.json) {
                self.recv = Some((p, i));
            }
        } else if !(ready && self.visible > t)
            && let Some((mut p, i)) = self.recv.take()
        {
            drop(i);
            p.term();
            let _ = p.child.wait();
            for r in std::mem::take(&mut self.reqs) {
                self.close_note(|a| matches!(a, Act::Answer(x) if *x == r.id));
            }
        }
        if ready && self.browse_until.is_some() && self.browse.is_none() {
            self.browse = Proc::spawn(&self.flags(&["browse", "--seconds", "12"]), false, false)
                .ok()
                .map(|p| p.0);
        }
        if ready {
            for o in self
                .outs
                .iter_mut()
                .filter(|o| o.proc.is_none() && o.done.is_none())
            {
                let mut a: Vec<&str> = vec!["send", "--to", &o.to];
                if o.url {
                    for u in &o.what {
                        a.extend(["--url", u]);
                    }
                } else {
                    a.push("--");
                    a.extend(o.what.iter().map(String::as_str));
                }
                match Proc::spawn(&a, false, false) {
                    Ok((p, _)) => (o.proc, o.status) = (Some(p), "sending"),
                    Err(_) => (o.status, o.done) = ("failed", Some(Instant::now())),
                }
                self.dirty = true;
            }
        }
    }

    fn fail(&mut self, why: &str) {
        self.error = why.into();
        self.visible = 0;
        self.browse_until = None;
        for o in self.outs.iter_mut().filter(|o| o.done.is_none()) {
            (o.status, o.done) = ("failed", Some(Instant::now()));
        }
        self.notify("AirDrop couldn't start", why, &[], None, 10000);
        self.dirty = true;
    }

    /// Read what Owly's commands printed; reap the ones that ended.
    fn pump(&mut self, ready: &[bool]) {
        // Order matches fds(): radio, receiver, browser, then each send.
        let mut i = 0;
        if self.radio.is_some() {
            if ready[i] {
                match self.radio.as_mut().and_then(Proc::lines) {
                    Some(ls) => {
                        if ls
                            .iter()
                            .any(|l| l.contains("\"ready\"") || l.contains(" is up: "))
                        {
                            self.ready = true;
                            self.dirty = true;
                        }
                    }
                    None => {
                        let was = self.ready;
                        (self.radio, self.ready) = (None, false);
                        let wanted = self.visible > now()
                            || self.browse_until.is_some()
                            || self.outs.iter().any(|o| o.done.is_none());
                        if !was && wanted {
                            self.fail(
                                "The Wi-Fi card couldn't start AirDrop. Run `owly doctor` for why.",
                            );
                        }
                        // A radio that stopped mid-session starts again; else owlyd goes.
                        if !(was && wanted) {
                            stop_owlyd();
                        }
                        self.dirty = true;
                    }
                }
            }
            i += 1;
        }
        if self.recv.is_some() {
            if ready[i] {
                match self.recv.as_mut().and_then(|r| r.0.lines()) {
                    Some(ls) => {
                        for l in ls {
                            if let Some(e) = self.event(&l) {
                                self.received(&e);
                            }
                        }
                    }
                    None => self.recv = None,
                }
            }
            i += 1;
        }
        if self.browse.is_some() {
            if ready[i] {
                match self.browse.as_mut().and_then(Proc::lines) {
                    Some(ls) => {
                        let found: Vec<Value> = ls.iter().filter_map(|l| self.peer(l)).collect();
                        for e in found {
                            let id = e["id"].as_str().unwrap_or_default().to_string();
                            let n = e["name"].as_str().unwrap_or(&id).to_string();
                            // A device answers by its service ID and its AWDL
                            // address: one row per name, the service ID kept.
                            match self.peers.iter_mut().find(|p| p.1 == n) {
                                Some(p) if p.0.contains(':') && !id.contains(':') => p.0 = id,
                                Some(_) => continue,
                                None if e["event"] == "receiver" => self.peers.push((id, n)),
                                None => continue,
                            }
                            self.dirty = true;
                        }
                    }
                    None => self.browse = None,
                }
            }
            i += 1;
        }
        let mut done = Vec::new();
        for o in self.outs.iter_mut().filter(|o| o.proc.is_some()) {
            if ready[i] {
                let p = o.proc.as_mut().expect("filtered");
                match p.lines() {
                    Some(ls) => {
                        for l in ls {
                            o.status = match l.as_str() {
                                "delivered" => "delivered",
                                "declined" => "declined",
                                l if l.starts_with("failed") => "failed",
                                _ => o.status,
                            };
                        }
                    }
                    None => {
                        o.proc = None;
                        o.done = Some(Instant::now());
                        if o.status == "sending" {
                            o.status = "failed";
                        }
                        done.push((o.name.clone(), o.status));
                    }
                }
            }
            i += 1;
        }
        for (name, st) in done {
            let s = match st {
                "delivered" => format!("Sent to {name}"),
                "declined" => format!("{name} declined"),
                _ => format!("Couldn't send to {name}"),
            };
            self.notify(&s, "", &[], None, 5000);
            self.dirty = true;
        }
    }

    fn fds(&self) -> Vec<PollFd<'_>> {
        let mut v = Vec::new();
        v.extend(
            self.radio
                .iter()
                .map(|p| PollFd::new(&p.out, PollFlags::IN)),
        );
        v.extend(
            self.recv
                .iter()
                .map(|p| PollFd::new(&p.0.out, PollFlags::IN)),
        );
        v.extend(
            self.browse
                .iter()
                .map(|p| PollFd::new(&p.out, PollFlags::IN)),
        );
        v.extend(
            self.outs
                .iter()
                .filter_map(|o| o.proc.as_ref())
                .map(|p| PollFd::new(&p.out, PollFlags::IN)),
        );
        v
    }

    /// Notify's replies (the notification ids) and action clicks.
    fn bus(&mut self) {
        let Some(bus) = &mut self.bus else { return };
        let Ok(msgs) = bus.read() else {
            self.bus = None;
            return;
        };
        for m in msgs {
            if m.kind == RETURN
                && let Val::UInt(id) = m.arg(0)
                && let Some(n) = self.notes.iter_mut().find(|n| n.0 == m.reply)
            {
                n.1 = *id as u32;
            } else if m.kind == SIGNAL && m.member == "ActionInvoked" {
                let (Val::UInt(id), Some(key)) = (m.arg(0), m.arg(1).str()) else {
                    continue;
                };
                let Some(act) = self
                    .notes
                    .iter()
                    .find(|n| n.1 == *id as u32)
                    .map(|n| n.2.clone())
                else {
                    continue;
                };
                match act {
                    Act::Answer(r) => self.answer(r, key == "accept"),
                    Act::Open(p) => open(&p),
                    Act::Off => self.off(),
                }
            } else if m.kind == SIGNAL
                && m.member == "NotificationClosed"
                && let Val::UInt(id) = m.arg(0)
            {
                // A prompt stays answerable from the companion app.
                self.notes
                    .retain(|n| n.1 != *id as u32 || matches!(n.2, Act::Answer(_)));
            }
        }
    }

    /// Owly's arguments, with `--json` where it has it.
    fn flags<'a>(&self, a: &[&'a str]) -> Vec<&'a str> {
        let mut v = a.to_vec();
        if self.json {
            v.insert(if a[0] == "radio" { 2 } else { 1 }, "--json");
        }
        v
    }

    /// One receiver line as a JSON event; Owly 0.5.0's text turned into
    /// the same events.
    fn event(&mut self, l: &str) -> Option<Value> {
        if self.json {
            return serde_json::from_str(l).ok();
        }
        if let Some(who) = l.strip_suffix(" wants to send:") {
            let sender = unquote(who.split(" (").next().unwrap_or(who));
            self.last += 1;
            self.asking = Some(Req {
                id: self.last,
                sender,
                items: Vec::new(),
            });
            return None;
        }
        if l == PROMPT.trim() {
            let r = self.asking.take()?;
            return Some(
                json!({"event": "request", "id": r.id, "sender": r.sender, "items": r.items, "timeout": 15}),
            );
        }
        if let Some(a) = &mut self.asking {
            // `"name" type size`, or `"url"` (the lines are trimmed).
            let end = l
                .strip_prefix('"')
                .and_then(|t| t.find("\" ").or(t.rfind('"')))?;
            a.items.push(unquote(&l[..end + 2]));
            return None;
        }
        let id = self.last;
        Some(match l {
            "the request was withdrawn" | "timed out" => json!({"event": "withdrawn", "id": id}),
            l if l.starts_with("transfer failed: ") => {
                json!({"event": "failed", "id": id, "reason": &l[17..]})
            }
            l if l.starts_with('/') => json!({"event": "received", "id": id, "paths": [l]}),
            l if l.starts_with('"') => json!({"event": "urls", "id": id, "urls": [unquote(l)]}),
            _ => return None,
        })
    }

    /// One browse line as a peer: JSON, or 0.5.0's `id "name" (address)`.
    fn peer(&self, l: &str) -> Option<Value> {
        if self.json {
            return serde_json::from_str(l).ok();
        }
        let (id, rest) = l.split_once(' ')?;
        let name = unquote(rest.trim_start().rsplit_once(" (")?.0);
        Some(json!({"event": "receiver", "id": id, "name": name}))
    }

    fn busy(&self) -> bool {
        self.radio.is_some() || !self.reqs.is_empty() || !self.outs.is_empty()
    }
}

/// A Rust `{:?}` string, as Owly 0.5.0 prints names.
fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s);
    s.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// Whether the installed Owly has the JSON Lines interface aosdrop speaks
/// (after 0.5.0).
fn json_cli() -> bool {
    Command::new("owly")
        .args(["radio", "up", "--help"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("--json"))
}

/// Owly's radio service stays up once started; with the radio given back,
/// stop it (polkit allows just this: dotfiles/etc/polkit-1/rules.d).
fn stop_owlyd() {
    let _ = Command::new("systemctl")
        .args(["stop", "--no-block", "--no-ask-password", "owlyd.service"])
        .stderr(Stdio::null())
        .status();
}

/// Open a received file or link on the desktop, through Hyprland, which
/// has the session's environment.
fn open(p: &str) {
    let q = format!("xdg-open '{}'", p.replace('\'', "'\\''"));
    let lua = q.replace('\\', "\\\\").replace('"', "\\\"");
    let _ = Command::new("hyprctl")
        .args(["dispatch", &format!("hl.dsp.exec_cmd(\"{lua}\")")])
        .stdout(Stdio::null())
        .status();
}

fn listener() -> io::Result<UnixListener> {
    if std::env::var("LISTEN_FDS").as_deref() == Ok("1") {
        use std::os::fd::FromRawFd;
        // SAFETY: with LISTEN_FDS=1 systemd hands us exactly one listening
        // socket as fd 3 (sd_listen_fds(3)), and nothing else owns it.
        #[allow(unsafe_code)]
        return Ok(unsafe { UnixListener::from_raw_fd(3) });
    }
    let p = runtime().join("aosdrop.sock");
    let _ = fs::remove_file(&p);
    UnixListener::bind(p)
}

fn serve() -> io::Result<()> {
    let l = listener()?;
    l.set_nonblocking(true)?;
    let mut d = D {
        bus: Bus::session().ok(),
        ..D::default()
    };
    if let Some(b) = &mut d.bus {
        let _ = b.watch("type='signal',interface='org.freedesktop.Notifications'");
    }
    if let Ok(h) = fs::read_to_string(history()) {
        for l in h.lines().rev().take(30) {
            let mut f = l.splitn(3, '\t');
            if let (Some(t), Some(from), Some(p)) = (f.next(), f.next(), f.next()) {
                d.recent
                    .insert(0, (t.parse().unwrap_or(0), from.into(), p.into()));
            }
        }
    }
    let mut clients: Vec<Client> = Vec::new();
    let mut quiet = Instant::now();
    loop {
        d.steer();
        if d.dirty {
            d.dirty = false;
            let s = d.state();
            clients.retain_mut(|c| !c.watch || c.s.write_all(s.as_bytes()).is_ok());
        }
        if d.busy() || !clients.is_empty() {
            quiet = Instant::now();
        } else if quiet.elapsed() >= IDLE {
            return Ok(());
        }
        let wait = if d.busy() || d.visible != 0 || d.browse_until.is_some() {
            Duration::from_secs(1)
        } else {
            IDLE.saturating_sub(quiet.elapsed())
                .max(Duration::from_millis(100))
        };
        let (lr, br, cr, pr) = {
            let mut fds = vec![PollFd::new(&l, PollFlags::IN)];
            if let Some(b) = &d.bus {
                fds.push(PollFd::new(b, PollFlags::IN));
            }
            let nb = fds.len();
            fds.extend(clients.iter().map(|c| PollFd::new(&c.s, PollFlags::IN)));
            let nc = fds.len();
            fds.extend(d.fds());
            let ts = Timespec {
                tv_sec: wait.as_secs() as _,
                tv_nsec: wait.subsec_nanos() as _,
            };
            match poll(&mut fds, Some(&ts)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r: Vec<bool> = fds.iter().map(|f| !f.revents().is_empty()).collect();
            (r[0], nb > 1 && r[1], r[nb..nc].to_vec(), r[nc..].to_vec())
        };
        if br {
            d.bus();
        }
        d.pump(&pr);
        // Clients: one line each, answered with the state; watchers stay.
        let mut keep = vec![true; clients.len()];
        for (i, c) in clients.iter_mut().enumerate() {
            if !cr[i] {
                continue;
            }
            let mut b = [0; 4096];
            match c.s.read(&mut b) {
                Ok(0) | Err(_) => keep[i] = false,
                Ok(n) => {
                    c.buf.extend_from_slice(&b[..n]);
                    while let Some(e) = c.buf.iter().position(|&x| x == b'\n') {
                        let line: Vec<u8> = c.buf.drain(..=e).collect();
                        let line = String::from_utf8_lossy(&line).trim().to_string();
                        c.watch |= d.command(&line);
                        d.steer();
                        let _ = c.s.write_all(d.state().as_bytes());
                        if !c.watch {
                            keep[i] = false;
                        }
                    }
                    if c.buf.len() > 1 << 16 {
                        keep[i] = false;
                    }
                }
            }
        }
        let mut k = keep.into_iter();
        clients.retain(|_| k.next().unwrap_or(false));
        if lr {
            while let Ok((s, _)) = l.accept() {
                // Blocking writes: a state line is small, and a client that
                // stops reading is dropped at its next failed write.
                let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
                clients.push(Client {
                    s,
                    buf: Vec::new(),
                    watch: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_owly_050_text() {
        let mut d = D::default();
        assert!(
            d.event(r#""Alex's \"Phone\"" ("iPhone15,2") wants to send:"#)
                .is_none()
        );
        assert!(
            d.event(r#""IMG 1.HEIC" public.heic 2400000 bytes"#)
                .is_none()
        );
        assert!(d.event(r#""https://example.com/a""#).is_none());
        let r = d.event("accept? [y/N]").expect("a request");
        assert_eq!(r["event"], "request");
        assert_eq!(r["sender"], r#"Alex's "Phone""#);
        assert_eq!(r["items"], json!(["IMG 1.HEIC", "https://example.com/a"]));
        let got = d.event("/tmp/Downloads/IMG 1.HEIC").expect("received");
        assert_eq!(
            (got["event"].as_str(), got["id"].as_u64()),
            (Some("received"), Some(1))
        );
        assert_eq!(
            d.event("timed out").expect("withdrawn")["event"],
            "withdrawn"
        );
        assert!(d.event("seen by [fe80::1]").is_none());
        let p = d
            .peer(r#"a4432b5c90d3   "Studio Mac (2)" ([fe80::1%4]:8770)"#)
            .expect("a peer");
        assert_eq!(
            (p["id"].as_str(), p["name"].as_str()),
            (Some("a4432b5c90d3"), Some("Studio Mac (2)"))
        );
    }

    #[test]
    fn json_flags_go_after_the_command() {
        let d = D {
            json: true,
            ..D::default()
        };
        assert_eq!(d.flags(&["radio", "up"]), ["radio", "up", "--json"]);
        assert_eq!(
            d.flags(&["receive", "--dir", "x"]),
            ["receive", "--json", "--dir", "x"]
        );
    }
}
