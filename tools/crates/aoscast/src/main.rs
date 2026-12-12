//! aoscast: Cast, Agent OS's screen recorder and live streamer.
//!
//! `aoscast serve` is started by aoscast.socket on the first command and exits
//! after a quiet minute with nothing recording or streaming: no idle cost.
//! Every command (keys, bar, companion tab, your agent) is one line on that
//! socket and gets the state back as one JSON line.

mod agent;
mod cfg;
mod clip;
mod picker;
mod pipe;
mod portal;
mod scene;

use gst::glib;
use pipe::{LIVE, REC, Sess};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

const USAGE: &str = "usage: aoscast record | stream | stop [record|stream] | toggle record|stream
               mark [label] | scene NAME|next | status | watch | pick
       aoscast set <key> <value>     (aoscast set, alone, lists the keys)
       aoscast key                   (stream key from stdin, into the keyring)
       aoscast clips [FILE]          (a highlight clip per mark of the newest recording)";

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(Into::into).unwrap_or_default()
}

fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into)
}

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = a.iter().map(String::as_str).collect();
    // Run by the screen-share portal as its picker (xdph.conf).
    if std::env::var_os("XDPH_WINDOW_SHARING_LIST").is_some() {
        return picker::run(words.contains(&"--allow-token"));
    }
    match words.as_slice() {
        ["serve", rest @ ..] => serve(rest == ["--test"]),
        ["set"] => {
            for (k, v) in cfg::KEYS {
                println!("{k:<8} {v}");
            }
            ExitCode::SUCCESS
        }
        ["set", k, v @ ..] => match cfg::set(k, &v.join(" ")) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&e),
        },
        ["key"] => key(),
        ["clips", f @ ..] => match clip::run(f.first().copied()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&e),
        },
        [
            "record" | "stream" | "stop" | "toggle" | "mark" | "scene" | "status" | "watch"
            | "pick",
            ..,
        ] => client(&a.join(" ")),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn fail(e: &str) -> ExitCode {
    eprintln!("aoscast: {e}");
    ExitCode::FAILURE
}

/// Send one command; print the state line that comes back (every line, for `watch`).
fn client(line: &str) -> ExitCode {
    let Ok(mut s) = UnixStream::connect(runtime().join("aoscast.sock")) else {
        return fail("not running (is the cast module installed? aoscast.socket starts it)");
    };
    if s.write_all(format!("{line}\n").as_bytes()).is_err() {
        return fail("lost the connection");
    }
    for l in BufReader::new(s).lines().map_while(Result::ok) {
        println!("{l}");
        if !line.starts_with("watch") {
            return if l.contains("\"err\":\"\"") {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
    }
    ExitCode::SUCCESS
}

fn secret(store: Option<&str>) -> Option<String> {
    let mut c = Command::new("secret-tool");
    match store {
        Some(_) => c.args(["store", "--label=Cast stream key"]),
        None => c.arg("lookup"),
    };
    let mut p = c
        .args(["service", "aoscast", "key", "stream"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    p.stdin
        .take()?
        .write_all(store.unwrap_or("").as_bytes())
        .ok()?;
    let o = p.wait_with_output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Read the stream key from stdin into the keyring.
fn key() -> ExitCode {
    let mut k = String::new();
    let _ = std::io::stdin().read_to_string(&mut k);
    match secret(Some(k.trim())) {
        Some(_) if !k.trim().is_empty() => ExitCode::SUCCESS,
        _ => fail("could not keep the key (no keyring, or an empty key)"),
    }
}

// ---- the server ------------------------------------------------------------

struct Client {
    s: UnixStream,
    buf: Vec<u8>,
    watch: bool,
}

#[derive(Default)]
struct St {
    sess: Option<Sess>,
    /// Outputs asked for while the portal picker is up.
    want: [bool; 2],
    picking: bool,
    test: bool,
    clients: Vec<Client>,
    err: String,
    /// Live bytes at the last tick, for the bitrate.
    last: u64,
    kbps: u64,
    marks: usize,
    quiet: Option<Instant>,
    main: Option<glib::MainLoop>,
}

thread_local!(static ST: RefCell<St> = RefCell::default());

fn serve(test: bool) -> ExitCode {
    let l = if std::env::var("LISTEN_FDS").as_deref() == Ok("1") {
        // SAFETY: with LISTEN_FDS=1 systemd hands us exactly one listening
        // socket, as fd 3, and nothing else owns it.
        #[allow(unsafe_code)]
        unsafe {
            UnixListener::from_raw_fd(3)
        }
    } else {
        let p = runtime().join("aoscast.sock");
        let _ = std::fs::remove_file(&p);
        match UnixListener::bind(&p) {
            Ok(l) => l,
            Err(e) => return fail(&e.to_string()),
        }
    };
    if let Err(e) = gst::init() {
        return fail(&e.to_string());
    }
    let _ = l.set_nonblocking(true);
    let main = glib::MainLoop::new(None, false);
    ST.with_borrow_mut(|s| {
        s.test = test;
        s.main = Some(main.clone());
        s.quiet = Some(Instant::now());
    });
    let _accept = glib::unix_fd_add_local(l.as_raw_fd(), glib::IOCondition::IN, move |_, _| {
        while let Ok((s, _)) = l.accept() {
            let _ = s.set_nonblocking(true);
            glib::unix_fd_add_local(s.as_raw_fd(), glib::IOCondition::IN, |fd, _| readable(fd));
            ST.with_borrow_mut(|st| {
                st.clients.push(Client {
                    s,
                    buf: Vec::new(),
                    watch: false,
                })
            });
        }
        glib::ControlFlow::Continue
    });
    glib::timeout_add_seconds_local(1, tick);
    main.run();
    let _ = std::fs::remove_file(runtime().join("aoscast"));
    ExitCode::SUCCESS
}

/// Once a second: the state to watchers while something runs; exit after a
/// quiet minute with nothing running and nobody watching.
fn tick() -> glib::ControlFlow {
    let quit = ST.with_borrow_mut(|st| {
        let busy = st.sess.is_some() || st.picking;
        if let Some(o) = st.sess.as_ref().and_then(|s| s.out[LIVE].as_ref()) {
            let b = o.bytes.load(Relaxed);
            st.kbps = b.saturating_sub(st.last) * 8 / 1000;
            st.last = b;
        }
        if busy {
            broadcast(st);
        }
        if busy || st.clients.iter().any(|c| c.watch) {
            st.quiet = None;
        } else if st
            .quiet
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs()
            >= 60
        {
            return st.main.clone();
        }
        None
    });
    if let Some(m) = quit {
        m.quit();
    }
    glib::ControlFlow::Continue
}

fn readable(fd: i32) -> glib::ControlFlow {
    let mut lines = Vec::new();
    let gone = ST.with_borrow_mut(|st| {
        let Some(c) = st.clients.iter_mut().find(|c| c.s.as_raw_fd() == fd) else {
            return true;
        };
        let mut b = [0; 4096];
        let gone = loop {
            match c.s.read(&mut b) {
                Ok(0) => break true,
                Ok(n) => c.buf.extend_from_slice(&b[..n]),
                Err(e) => break e.kind() != std::io::ErrorKind::WouldBlock,
            }
        };
        while let Some(i) = c.buf.iter().position(|&x| x == b'\n') {
            let l: Vec<u8> = c.buf.drain(..=i).collect();
            lines.push(String::from_utf8_lossy(&l).trim().to_string());
        }
        if c.buf.len() > 65536 {
            return true;
        }
        gone
    });
    for l in lines {
        let reply = command(&l, fd);
        ST.with_borrow_mut(|st| {
            if let Some(c) = st.clients.iter_mut().find(|c| c.s.as_raw_fd() == fd) {
                let _ = c.s.write_all(reply.as_bytes());
            }
        });
    }
    if gone {
        // Returning Break ends this fd's watch; then the socket closes.
        ST.with_borrow_mut(|st| st.clients.retain(|c| c.s.as_raw_fd() != fd));
        return glib::ControlFlow::Break;
    }
    glib::ControlFlow::Continue
}

/// Run one command line; the state comes back.
fn command(line: &str, fd: i32) -> String {
    let (c, arg) = line.split_once(' ').unwrap_or((line, ""));
    let out = |a: &str| match a {
        "record" => Some(REC),
        "stream" => Some(LIVE),
        _ => None,
    };
    let r = match (c, arg.trim()) {
        ("record", "") => want(REC, Some(true)),
        ("stream", "") => want(LIVE, Some(true)),
        ("toggle", a) => out(a).map_or(Err("toggle record or toggle stream".into()), |i| {
            want(i, None)
        }),
        ("stop", "") => want(REC, Some(false)).and(want(LIVE, Some(false))),
        ("stop", a) => out(a).map_or(Err("stop, stop record or stop stream".into()), |i| {
            want(i, Some(false))
        }),
        ("mark", label) => mark(label),
        ("scene", name) => scene(name),
        // In its own process: cutting reads the whole recording.
        ("clips", "") => std::env::current_exe()
            .and_then(|e| Command::new(e).arg("clips").stdout(Stdio::null()).spawn())
            .map(drop)
            .map_err(|e| e.to_string()),
        ("set", kv) => kv
            .split_once(' ')
            .map_or(Err("set <key> <value>".into()), |(k, v)| {
                cfg::set(k, v.trim())
            }),
        ("pick", "") => {
            let _ = std::fs::remove_file(portal::token_file());
            Ok(())
        }
        ("watch", "") => {
            ST.with_borrow_mut(|st| {
                if let Some(c) = st.clients.iter_mut().find(|c| c.s.as_raw_fd() == fd) {
                    c.watch = true;
                }
            });
            Ok(())
        }
        ("status", "") => Ok(()),
        _ => Err(format!("unknown command: {line}")),
    };
    ST.with_borrow_mut(|st| {
        if let Err(e) = r {
            st.err = e;
        } else if c != "status" && c != "watch" {
            st.err.clear();
        }
        let s = state(st);
        // Everyone else sees the change too.
        if c != "status" && c != "watch" {
            broadcast(st);
        }
        s
    })
}

fn running(st: &St, i: usize) -> bool {
    st.sess
        .as_ref()
        .and_then(|s| s.out[i].as_ref())
        .is_some_and(|o| !o.stopping)
        || (st.picking && st.want[i])
}

/// Turn output `i` on or off (None flips it).
fn want(i: usize, on: Option<bool>) -> Result<(), String> {
    let start = ST.with_borrow_mut(|st| {
        let on = on.unwrap_or(!running(st, i));
        if on == running(st, i) {
            return Ok(false);
        }
        if !on {
            st.want[i] = false;
            if let Some(s) = st.sess.as_mut() {
                s.detach(i);
            }
            return Ok(false);
        }
        if i == LIVE && cfg::load().server.is_empty() {
            return Err("no server: aoscast set server rtmp://… (and aoscast key)".to_string());
        }
        st.want[i] = true;
        match st.sess.as_mut() {
            Some(s) => attach(s, i).map(|_| false),
            None if st.picking => Ok(false),
            None => {
                st.picking = true;
                Ok(true)
            }
        }
    })?;
    if start {
        // The portal only when a scene shows the screen.
        let ask =
            !ST.with_borrow(|st| st.test) && scene::load().sources.contains(&scene::Kind::Screen);
        std::thread::spawn(move || {
            let r = if ask {
                portal::open().map(Some)
            } else {
                Ok(None)
            };
            glib::MainContext::default().invoke(move || opened(r));
        });
    }
    Ok(())
}

/// The portal answered: build the graph and start what was asked for.
fn opened(r: Result<Option<portal::Screen>, String>) {
    ST.with_borrow_mut(|st| {
        st.picking = false;
        let want = std::mem::take(&mut st.want);
        let cast = match r {
            Ok(c) => c,
            Err(e) => {
                st.err = e;
                return broadcast(st);
            }
        };
        if !want.contains(&true) {
            return broadcast(st);
        }
        match Sess::new(cast, &cfg::load(), bus) {
            Ok(mut s) => {
                for i in [REC, LIVE].into_iter().filter(|&i| want[i]) {
                    if let Err(e) = attach(&mut s, i) {
                        st.err = e;
                    }
                }
                if s.idle() {
                    drop(s);
                } else {
                    s.agent = (agent_state(), watch_agents());
                    s.draw_agent(s.agent.0);
                    let on = s.scenes.on[s.agent.0 as usize].clone();
                    st.sess = Some(s);
                    if let Some(n) = on {
                        glib::idle_add_local_once(move || drop(scene(&n)));
                    }
                }
            }
            Err(e) => st.err = e,
        }
        broadcast(st);
    });
}

fn attach(s: &mut Sess, i: usize) -> Result<(), String> {
    let c = cfg::load();
    if i == REC {
        std::fs::create_dir_all(&c.dir).map_err(|e| format!("{}: {e}", c.dir.display()))?;
        let now = glib::DateTime::now_local()
            .and_then(|d| d.format("%Y-%m-%d %H-%M-%S"))
            .map_or_else(|_| "now".into(), |s| s.to_string());
        let f = c.dir.join(format!("Cast {now}.mp4"));
        let f = f.to_string_lossy();
        s.attach(REC, &f, &f)
    } else {
        let key = secret(None).unwrap_or_default();
        let url = match (key.is_empty(), c.server.starts_with("srt://")) {
            (true, _) => c.server.clone(),
            (false, true) => {
                let sep = if c.server.contains('?') { '&' } else { '?' };
                format!("{}{sep}streamid={key}", c.server)
            }
            (false, false) => format!("{}/{key}", c.server.trim_end_matches('/')),
        };
        s.attach(LIVE, &url, &c.server)
    }
}

/// Messages from the graph: an output finished or failed, or the capture did.
fn bus(m: &gst::Message) {
    use gst::MessageView as V;
    ST.with_borrow_mut(|st| {
        let Some(s) = st.sess.as_mut() else { return };
        let inner = match m.view() {
            V::Element(e) if e.structure().is_some_and(|s| s.name() == "GstBinForwarded") => e
                .structure()
                .and_then(|s| s.get::<gst::Message>("message").ok()),
            _ => None,
        };
        let m = inner.as_ref().unwrap_or(m);
        match m.view() {
            V::Eos(_) => {
                if let Some(i) = s.owner(m) {
                    s.done(i);
                }
            }
            V::Error(e) => {
                let what = e.error().message().to_string();
                eprintln!("aoscast: {what} ({:?})", e.debug());
                st.err = match s.owner(m) {
                    Some(i) => {
                        s.done(i);
                        format!("{}: {what}", ["recording", "stream"][i])
                    }
                    None => {
                        st.sess = None;
                        format!("capture stopped: {what}")
                    }
                };
            }
            _ => return,
        }
        if st.sess.as_ref().is_some_and(Sess::idle) {
            st.sess = None;
        }
        broadcast(st);
    });
}

/// Switch scenes by name (or `next`), gliding on a 60 Hz timer that runs only
/// while sources move.
fn scene(name: &str) -> Result<(), String> {
    ST.with_borrow_mut(|st| {
        let s = st.sess.as_mut().ok_or("nothing is recording or live")?;
        let n = match name {
            "next" => (s.scene + 1) % s.scenes.scenes.len(),
            _ => s
                .scenes
                .scenes
                .iter()
                .position(|x| x.0.eq_ignore_ascii_case(name))
                .ok_or(format!("no scene {name}"))?,
        };
        Ok::<bool, String>(s.show(n))
    })?
    .then(|| {
        glib::timeout_add_local(std::time::Duration::from_millis(16), || {
            if ST.with_borrow_mut(|st| st.sess.as_mut().is_some_and(Sess::step)) {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        })
    });
    Ok(())
}

/// Your agents' state from aoslive's file: 0 idle, 1 working, 2 asking you.
/// No file (no agent, or no notification centre) reads as idle.
fn agent_state() -> u8 {
    let s = std::fs::read_to_string(runtime().join("aoslive")).unwrap_or_default();
    let n: Vec<u32> = s
        .split_whitespace()
        .map(|v| v.parse().unwrap_or(0))
        .collect();
    match (n.get(1), n.get(2)) {
        (_, Some(1..)) => 2,
        (Some(1..), _) => 1,
        _ => 0,
    }
}

/// Watch that file while something records or streams (inotify; nothing polls).
fn watch_agents() -> Option<gio::FileMonitor> {
    use gio::prelude::*;
    let m = gio::File::for_path(runtime().join("aoslive"))
        .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        .ok()?;
    m.connect_changed(|_, _, _, _| agent_changed());
    Some(m)
}

/// An agent started, asked or finished: mark the recording, and show the
/// scene the scenes file names for it.
fn agent_changed() {
    let now = agent_state();
    let Some((was, rec, on)) = ST.with_borrow_mut(|st| {
        let s = st.sess.as_mut().filter(|s| s.agent.0 != now)?;
        let was = std::mem::replace(&mut s.agent.0, now);
        s.draw_agent(now);
        Some((was, s.out[REC].is_some(), s.scenes.on[now as usize].clone()))
    }) else {
        return;
    };
    let label = match (was, now) {
        (_, 2) => "agent asks",
        (0, 1) => "agent starts",
        (_, 0) => "agent done",
        _ => "",
    };
    if rec && !label.is_empty() {
        let _ = mark(label);
    }
    if let Some(n) = on {
        let _ = scene(&n);
    }
    ST.with_borrow_mut(broadcast);
}

fn mark(label: &str) -> Result<(), String> {
    ST.with_borrow_mut(|st| {
        let o = st
            .sess
            .as_ref()
            .and_then(|s| s.out[REC].as_ref())
            .ok_or("nothing is recording")?;
        let t = o.t0.elapsed().as_secs();
        let line = format!(
            "{:02}:{:02}:{:02} {}\n",
            t / 3600,
            t / 60 % 60,
            t % 60,
            if label.is_empty() { "mark" } else { label }
        );
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{}.marks", o.to.trim_end_matches(".mp4")))
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| e.to_string())?;
        st.marks += 1;
        Ok(())
    })
}

fn js(s: &str) -> String {
    let mut o = String::from('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// The state as one JSON line: `{"state":{...}}`.
fn state(st: &St) -> String {
    let c = cfg::load();
    let o = |i: usize| st.sess.as_ref().and_then(|s| s.out[i].as_ref());
    let secs = |i: usize| o(i).map_or("null".into(), |o| o.t0.elapsed().as_secs().to_string());
    // Scene names: the running session's, else the file's.
    let names: Vec<String> = match &st.sess {
        Some(s) => s.scenes.scenes.iter().map(|x| js(&x.0)).collect(),
        None => scene::load().scenes.iter().map(|x| js(&x.0)).collect(),
    };
    format!(
        "{{\"state\":{{\"rec\":{},\"live\":{},\"picking\":{},\"stopping\":{},\"enc\":{},\"file\":{},\"mb\":{},\"server\":{},\"kbps\":{},\"drops\":{},\"marks\":{},\"bitrate\":{},\"fps\":{},\"scene\":{},\"scenes\":[{}],\"err\":{}}}}}\n",
        secs(REC),
        secs(LIVE),
        st.picking,
        (0..2).any(|i| o(i).is_some_and(|o| o.stopping)),
        js(st.sess.as_ref().map_or("", |s| s.enc)),
        js(o(REC).map_or("", |o| &o.to)),
        o(REC).map_or(0, |o| o.bytes.load(Relaxed) >> 20),
        js(&c.server),
        if o(LIVE).is_some() { st.kbps } else { 0 },
        o(LIVE).map_or(0, |o| o.drops.load(Relaxed)),
        st.marks,
        c.bitrate,
        c.fps,
        js(st.sess.as_ref().map_or("", |s| &s.scenes.scenes[s.scene].0)),
        names.join(","),
        js(&st.err),
    )
}

/// The state to every watcher, and the bar's file: `rec`, `live`, both, or gone.
fn broadcast(st: &mut St) {
    let s = state(st);
    // A watcher that went away is dropped when its socket reads end-of-file.
    for c in st.clients.iter_mut().filter(|c| c.watch) {
        let _ = c.s.write_all(s.as_bytes());
    }
    let on: Vec<&str> = [(REC, "rec"), (LIVE, "live")]
        .into_iter()
        .filter(|&(i, _)| running(st, i))
        .map(|x| x.1)
        .collect();
    let f = runtime().join("aoscast");
    if on.is_empty() {
        st.marks = 0;
        let _ = std::fs::remove_file(f);
    } else if std::fs::read_to_string(&f).ok().as_deref() != Some(&on.join(" ")) {
        let _ = std::fs::write(f, on.join(" "));
    }
}
