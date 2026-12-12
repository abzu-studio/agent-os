//! The engine, `aosmail serve`: systemd starts it on the first connection to
//! `$XDG_RUNTIME_DIR/aosmail.sock` (the window, the companion tab, the sync
//! timer) and it exits a minute after the last one leaves with nothing to do.
//!
//! Lines in, one command each; JSON lines out. `watch` streams the state
//! (`{"state":..}`) on every change; `follow` does too, for a script, without
//! counting as someone looking (new mail then also notifies). The rest:
//!
//!   sync                     fetch new mail, then sort it
//!   read <id>                its text, to this client: {"list":"body",..}
//!   done <id>                archive it on the server
//!   later <id>               back in focus tomorrow morning
//!   focus|fyi|filed <id>     move it to that lane
//!   draft <id> <json text>   keep the user's reply
//!   redraft <id> <tone>      ask the agent for a new one (brief, warm, formal)
//!   send <id>                send its draft as the reply, then archive it
//!   new <json>               send {"from","to","subject","body"}
//!   fileall                  archive everything filed
//!
//! IMAP, SMTP and the agent block, so they run on one worker thread; the
//! socket loop stays responsive and changes the store under a lock.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};

use crate::imap::{Auth, Imap};
use crate::net::Res;
use crate::store::{self, Account, Inbox, Item, Lane};
use crate::{agent, auth, mime, smtp};

/// No one connected and nothing to do this long: exit.
const LINGER: Duration = Duration::from_secs(60);
/// Someone looking: check for new mail this often.
/// Agent runs at once while sorting a first sync.
const RUNS: usize = 3;
const EVERY: Duration = Duration::from_secs(120);
/// Mail older than this isn't fetched.
const DAYS: i64 = 30;
/// On an account's first sync, only this many unread messages are sorted.
const FIRST: usize = 36;

pub fn sock() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("aosmail.sock")
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The local time zone's offset from UTC in seconds, from `date` once.
pub fn offset() -> i64 {
    static O: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *O.get_or_init(|| {
        let o = Command::new("date")
            .arg("+%z")
            .output()
            .map(|o| o.stdout)
            .unwrap_or_default();
        let z = String::from_utf8_lossy(&o);
        let z = z.trim();
        let v: i64 = z.get(1..).and_then(|v| v.parse().ok()).unwrap_or(0);
        let s = (v / 100 * 60 + v % 100) * 60;
        if z.starts_with('-') { -s } else { s }
    })
}

/// Tomorrow at 08:00, local time.
fn morning() -> i64 {
    let o = offset();
    ((now() + o).div_euclid(86400) + 1) * 86400 + 8 * 3600 - o
}

#[derive(Default)]
pub struct Engine {
    accts: Vec<Account>,
    boxes: Vec<Inbox>,
    busy: String,
    err: String,
    /// Archived or sent here, still on the server until the worker is done.
    gone: Vec<(usize, u32)>,
    changed: bool,
    /// The window or the companion tab is open: no notifications.
    looking: bool,
}

enum Job {
    Sync {
        quiet: bool,
    },
    Done(usize, u32),
    Send {
        a: usize,
        uid: Option<u32>,
        to: Vec<String>,
        cc: Vec<String>,
        subject: String,
        body: String,
    },
    Redraft(usize, u32, String),
}

type Shared = Arc<Mutex<Engine>>;

fn lock(e: &Shared) -> MutexGuard<'_, Engine> {
    e.lock().unwrap_or_else(|p| p.into_inner())
}

impl Engine {
    fn find(&self, id: &str) -> Option<(usize, u32)> {
        let (addr, uid) = id.rsplit_once('/')?;
        let a = self.accts.iter().position(|x| x.addr == addr)?;
        Some((a, uid.parse().ok()?))
    }

    fn item(&mut self, (a, uid): (usize, u32)) -> Option<&mut Item> {
        self.boxes
            .get_mut(a)?
            .items
            .iter_mut()
            .find(|i| i.uid == uid)
    }

    fn save(&mut self, a: usize) {
        if let (Some(b), Some(x)) = (self.boxes.get(a), self.accts.get(a)) {
            b.save(&x.addr);
        }
        self.changed = true;
    }

    pub fn state(&mut self) -> Value {
        let t = now();
        for a in 0..self.boxes.len() {
            let mut woke = false;
            for i in &mut self.boxes[a].items {
                if i.lane == Lane::Later && i.until <= t {
                    (i.lane, i.until, woke) = (Lane::Focus, 0, true);
                }
            }
            if woke {
                self.save(a);
            }
        }
        let mut items: Vec<Value> = Vec::new();
        for (a, b) in self.accts.iter().zip(&self.boxes) {
            for i in &b.items {
                if self
                    .gone
                    .iter()
                    .any(|g| self.accts[g.0].addr == a.addr && g.1 == i.uid)
                {
                    continue;
                }
                items.push(json!({
                    "id": format!("{}/{}", a.addr, i.uid), "lane": i.lane, "kind": i.kind,
                    "name": i.name, "addr": i.addr, "subject": i.subject, "date": i.date,
                    "brief": i.brief, "due": i.due, "draft": i.draft, "tone": i.tone,
                    "atts": i.atts, "until": i.until,
                }));
            }
        }
        items.sort_by_key(|v| -v["date"].as_i64().unwrap_or(0));
        json!({"state": {
            "accounts": self.accts.iter().map(|a| &a.addr).collect::<Vec<_>>(),
            "busy": self.busy, "err": self.err, "agent": agent::label().unwrap_or(""),
            "offset": offset(), "items": items,
        }})
    }
}

struct Client {
    s: UnixStream,
    buf: Vec<u8>,
    /// 0 not watching, 1 a script following, 2 someone looking.
    watch: u8,
}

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

pub fn serve() -> Res<()> {
    let ln = listener().map_err(|e| e.to_string())?;
    ln.set_nonblocking(true).map_err(|e| e.to_string())?;
    let accts = store::accounts();
    let e: Shared = Arc::new(Mutex::new(Engine {
        boxes: accts.iter().map(|a| Inbox::load(&a.addr)).collect(),
        accts,
        ..Default::default()
    }));
    let (tx, rx) = channel();
    let (wake_r, wake_w) = UnixStream::pair().map_err(|e| e.to_string())?;
    wake_r.set_nonblocking(true).map_err(|e| e.to_string())?;
    // Jobs sent and not finished yet.
    let jobs = Arc::new(AtomicUsize::new(0));
    {
        let (e, jobs) = (e.clone(), jobs.clone());
        std::thread::spawn(move || worker(&e, &rx, &wake_w, &jobs));
    }
    let push = |j: Job| {
        jobs.fetch_add(1, Ordering::SeqCst);
        let _ = tx.send(j);
    };
    let mut cl: Vec<Client> = Vec::new();
    let mut quiet_since = Instant::now();
    let mut last_sync: Option<Instant> = None;
    loop {
        let looking = cl.iter().any(|c| c.watch == 2);
        lock(&e).looking = looking;
        if looking && last_sync.is_none_or(|t| t.elapsed() >= EVERY) {
            last_sync = Some(Instant::now());
            push(Job::Sync { quiet: true });
        }
        let wait = Timespec {
            tv_sec: 5,
            tv_nsec: 0,
        };
        {
            let mut fds = vec![
                PollFd::new(&ln, PollFlags::IN),
                PollFd::new(&wake_r, PollFlags::IN),
            ];
            fds.extend(cl.iter().map(|c| PollFd::new(&c.s, PollFlags::IN)));
            match poll(&mut fds, Some(&wait)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        let _ = (&wake_r).read(&mut [0; 64]);
        while let Ok((s, _)) = ln.accept() {
            let _ = s.set_nonblocking(true);
            cl.push(Client {
                s,
                buf: Vec::new(),
                watch: 0,
            });
        }
        let mut i = 0;
        while i < cl.len() {
            let mut b = [0; 65536];
            let alive = loop {
                match cl[i].s.read(&mut b) {
                    Ok(0) => break false,
                    Ok(n) => cl[i].buf.extend_from_slice(&b[..n]),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break true,
                    Err(_) => break false,
                }
            };
            while let Some(n) = cl[i].buf.iter().position(|&c| c == b'\n') {
                let l: Vec<u8> = cl[i].buf.drain(..=n).collect();
                let l = String::from_utf8_lossy(&l).trim().to_owned();
                if l == "sync" {
                    last_sync = Some(Instant::now());
                }
                command(&e, &push, &mut cl[i], &l);
            }
            if alive {
                i += 1;
            } else {
                cl.remove(i);
            }
        }
        let msg = {
            let mut g = lock(&e);
            std::mem::take(&mut g.changed).then(|| g.state().to_string() + "\n")
        };
        if let Some(m) = msg {
            cl.retain_mut(|c| c.watch == 0 || c.s.write_all(m.as_bytes()).is_ok());
        }
        if !cl.is_empty() || jobs.load(Ordering::SeqCst) > 0 {
            quiet_since = Instant::now();
        } else if quiet_since.elapsed() >= LINGER {
            if std::env::var_os("LISTEN_FDS").is_none() {
                let _ = std::fs::remove_file(sock());
            }
            return Ok(());
        }
    }
}

/// One command line.
fn command(e: &Shared, push: &impl Fn(Job), c: &mut Client, l: &str) {
    let (k, v) = l.split_once(' ').unwrap_or((l, ""));
    let mut g = lock(e);
    let id = v.split_once(' ').map_or(v, |x| x.0);
    let it = g.find(id);
    let job = match (k, it) {
        ("watch", _) => {
            c.watch = 2;
            g.changed = true;
            None
        }
        ("follow", _) => {
            c.watch = 1;
            g.changed = true;
            None
        }
        ("sync", _) => Some(Job::Sync { quiet: false }),
        ("read", Some((a, uid))) => {
            let text = store::text(&g.accts[a].addr, uid);
            let _ = writeln!(c.s, "{}", json!({"list": "body", "id": id, "text": text}));
            None
        }
        ("done", Some(x)) => {
            g.gone.push(x);
            g.changed = true;
            Some(Job::Done(x.0, x.1))
        }
        ("later", Some(x)) => {
            if let Some(i) = g.item(x) {
                (i.lane, i.until) = (Lane::Later, morning());
            }
            g.save(x.0);
            None
        }
        ("focus" | "fyi" | "filed", Some(x)) => {
            if let Some(i) = g.item(x) {
                i.lane = match k {
                    "focus" => Lane::Focus,
                    "fyi" => Lane::Fyi,
                    _ => Lane::Filed,
                };
                if i.lane == Lane::Filed && i.kind.is_empty() {
                    i.kind = "other".into();
                }
            }
            g.save(x.0);
            None
        }
        ("draft", Some(x)) => {
            let t: String =
                serde_json::from_str(v.split_once(' ').map_or("", |x| x.1)).unwrap_or_default();
            if let Some(i) = g.item(x) {
                i.draft = t;
            }
            g.save(x.0);
            None
        }
        ("redraft", Some(x)) => {
            let tone = v.split_once(' ').map_or("brief", |x| x.1.trim()).to_owned();
            if let Some(i) = g.item(x) {
                i.tone.clone_from(&tone);
            }
            Some(Job::Redraft(x.0, x.1, tone))
        }
        ("send", Some(x)) => {
            let Some(i) = g.item(x).cloned() else {
                return;
            };
            if i.draft.trim().is_empty() {
                return;
            }
            let to = if i.reply_to.is_empty() {
                i.addr.clone()
            } else {
                i.reply_to.clone()
            };
            g.gone.push(x);
            g.changed = true;
            Some(Job::Send {
                a: x.0,
                uid: Some(x.1),
                subject: if i.subject.to_ascii_lowercase().starts_with("re:") {
                    i.subject.clone()
                } else {
                    format!("Re: {}", i.subject)
                },
                body: i.draft,
                cc: Vec::new(),
                to: vec![to],
            })
        }
        ("new", _) => {
            let j: Value = serde_json::from_str(v).unwrap_or_default();
            let s = |k: &str| j[k].as_str().unwrap_or("").trim().to_owned();
            let a = g
                .accts
                .iter()
                .position(|x| x.addr == s("from"))
                .unwrap_or(0);
            let to = mime::addrs(&s("to"));
            (a < g.accts.len() && !to.is_empty() && !s("body").is_empty()).then(|| Job::Send {
                a,
                uid: None,
                to,
                cc: mime::addrs(&s("cc")),
                subject: s("subject"),
                body: s("body"),
            })
        }
        ("fileall", _) => {
            let mut all = Vec::new();
            for (a, b) in g.boxes.iter().enumerate() {
                all.extend(
                    b.items
                        .iter()
                        .filter(|i| i.lane == Lane::Filed)
                        .map(|i| (a, i.uid)),
                );
            }
            for x in &all {
                push(Job::Done(x.0, x.1));
            }
            g.gone.extend(all);
            g.changed = true;
            None
        }
        _ => None,
    };
    if let Some(j) = job {
        if g.busy.is_empty() {
            "working".clone_into(&mut g.busy);
        }
        drop(g);
        push(j);
    }
}

fn worker(e: &Shared, rx: &Receiver<Job>, wake: &UnixStream, jobs: &AtomicUsize) {
    let mut ses: HashMap<usize, Imap> = HashMap::new();
    let poke = || {
        let _ = (&*wake).write(&[1]);
    };
    let set = |busy: &str, err: Option<String>| {
        let mut g = lock(e);
        busy.clone_into(&mut g.busy);
        if let Some(x) = err {
            g.err = x;
        }
        g.changed = true;
        drop(g);
        poke();
    };
    while let Ok(job) = rx.recv() {
        let r = run(e, &mut ses, &set, job);
        jobs.fetch_sub(1, Ordering::SeqCst);
        set("", Some(r.err().unwrap_or_default()));
    }
}

fn run(
    e: &Shared,
    ses: &mut HashMap<usize, Imap>,
    set: &(impl Fn(&str, Option<String>) + Sync),
    job: Job,
) -> Res<()> {
    match job {
        Job::Sync { quiet } => sync(e, ses, set, quiet),
        Job::Done(a, uid) => {
            set("filing", None);
            let r = with(e, ses, a, |i, arch| i.file(uid, arch));
            finish(e, a, uid, r.is_ok());
            r
        }
        Job::Send {
            a,
            uid,
            to,
            cc,
            subject,
            body,
        } => {
            set("sending", None);
            let r = send(e, ses, a, uid, &to, &cc, &subject, &body);
            if let Some(uid) = uid {
                // Sent: the thread is done. Not sent: it comes back with its draft.
                let filed = r.is_ok() && with(e, ses, a, |i, arch| i.file(uid, arch)).is_ok();
                finish(e, a, uid, filed);
            }
            r
        }
        Job::Redraft(a, uid, tone) => {
            set("drafting", None);
            let (it, me) = {
                let mut g = lock(e);
                let me = me(&g.accts[a]);
                (g.item((a, uid)).cloned(), me)
            };
            let d = it.and_then(|it| agent::redraft(&it, &store::text(&me.1, uid), &me.0, &tone));
            let mut g = lock(e);
            if let (Some(d), Some(i)) = (d, g.item((a, uid))) {
                i.draft = d;
            }
            g.save(a);
            Ok(())
        }
    }
}

/// (display name, address).
fn me(a: &Account) -> (String, String) {
    (
        if a.name.is_empty() {
            a.addr.clone()
        } else {
            a.name.clone()
        },
        a.addr.clone(),
    )
}

/// Drop a message from the store once it's off the server; else bring it back.
fn finish(e: &Shared, a: usize, uid: u32, ok: bool) {
    let mut g = lock(e);
    g.gone.retain(|x| *x != (a, uid));
    if ok {
        let addr = g.accts[a].addr.clone();
        g.boxes[a].items.retain(|i| i.uid != uid);
        store::drop_text(&addr, uid);
    }
    g.save(a);
}

/// Run `f` on the account's session (signing in if needed, once more if it dropped).
fn with<T>(
    e: &Shared,
    ses: &mut HashMap<usize, Imap>,
    a: usize,
    f: impl Fn(&mut Imap, &str) -> Res<T>,
) -> Res<T> {
    let arch = lock(e).boxes[a].archive.clone();
    for attempt in 0..2 {
        let i = match ses.entry(a) {
            Entry::Occupied(o) => o.into_mut(),
            Entry::Vacant(v) => {
                let acct = lock(e).accts[a].clone();
                let mut i = connect(&acct)?;
                i.inbox()?;
                v.insert(i)
            }
        };
        match f(i, &arch) {
            Ok(v) => return Ok(v),
            Err(x) if attempt == 1 => return Err(x),
            Err(_) => {
                ses.remove(&a);
            }
        }
    }
    unreachable!()
}

fn connect(a: &Account) -> Res<Imap> {
    let c = auth::credential(a)?;
    let auth = if a.login == store::Login::Password {
        Auth::Password(&c)
    } else {
        Auth::Token(&c)
    };
    Imap::login(&a.imap.0, a.imap.1, &a.user, auth).map_err(|x| format!("{}: {x}", a.addr))
}

#[allow(clippy::too_many_arguments)]
fn send(
    e: &Shared,
    ses: &mut HashMap<usize, Imap>,
    a: usize,
    uid: Option<u32>,
    to: &[String],
    cc: &[String],
    subject: &str,
    body: &str,
) -> Res<()> {
    let (acct, orig, sent) = {
        let mut g = lock(e);
        let orig = uid.and_then(|u| g.item((a, u)).cloned());
        (g.accts[a].clone(), orig, g.boxes[a].sent.clone())
    };
    let reply = orig.map(|i| mime::Mail {
        name: i.name,
        addr: i.addr,
        date: i.date,
        id: i.msgid,
        refs: i.refs,
        text: store::text(&acct.addr, uid.unwrap_or(0)),
        ..Default::default()
    });
    let me = me(&acct);
    let (_, msg) = mime::compose(&mime::Out {
        from: (if acct.name.is_empty() { "" } else { &me.0 }, &acct.addr),
        to,
        cc,
        subject,
        body,
        reply: reply.as_ref(),
        now: now(),
    });
    let c = auth::credential(&acct)?;
    let au = if acct.login == store::Login::Password {
        Auth::Password(&c)
    } else {
        Auth::Token(&c)
    };
    let rcpt: Vec<String> = to.iter().chain(cc).cloned().collect();
    smtp::send(
        &acct.smtp.0,
        acct.smtp.1,
        &acct.user,
        au,
        &acct.addr,
        &rcpt,
        &msg,
    )?;
    // Gmail and Microsoft keep what SMTP sends; other servers need a copy in Sent.
    let h = acct.smtp.0.to_ascii_lowercase();
    if !sent.is_empty()
        && ![
            "gmail.com",
            "googlemail.com",
            "office365.com",
            "outlook.com",
        ]
        .iter()
        .any(|d| h.ends_with(d))
    {
        let _ = with(e, ses, a, |i, _| i.append(&sent, &msg));
    }
    Ok(())
}

fn sync(
    e: &Shared,
    ses: &mut HashMap<usize, Imap>,
    set: &(impl Fn(&str, Option<String>) + Sync),
    quiet: bool,
) -> Res<()> {
    let n = lock(e).accts.len();
    let mut err = Vec::new();
    let mut news: Vec<(String, String)> = Vec::new();
    for a in 0..n {
        set("syncing", None);
        if let Err(x) = fetch(e, ses, a) {
            ses.remove(&a);
            err.push(x);
            continue;
        }
        // Sort what's new: a few agent runs at once, each batch showing as it lands.
        let (todo, me) = {
            let g = lock(e);
            let addr = g.accts[a].addr.clone();
            let b: Vec<(Item, String)> = g.boxes[a]
                .items
                .iter()
                .filter(|i| i.lane == Lane::New)
                .map(|i| (i.clone(), store::text(&addr, i.uid)))
                .collect();
            (b, me(&g.accts[a]))
        };
        let me = format!("{} <{}>", me.0, me.1);
        let agent = agent::label().is_some();
        if !todo.is_empty() {
            set(if agent { "sorting" } else { "syncing" }, None);
        }
        let news = std::sync::Mutex::new(&mut news);
        for group in todo.chunks(agent::BATCH * RUNS) {
            std::thread::scope(|sc| {
                for batch in group.chunks(agent::BATCH) {
                    let (me, news) = (&me, &news);
                    sc.spawn(move || {
                        let refs: Vec<(&Item, String)> =
                            batch.iter().map(|(i, t)| (i, t.clone())).collect();
                        let v = if agent {
                            agent::sort(&refs, me)
                        } else {
                            batch.iter().map(|(i, _)| agent::rule(i)).collect()
                        };
                        let mut g = lock(e);
                        for v in v {
                            if let Some(i) = g.item((a, v.uid)) {
                                (i.lane, i.kind, i.brief, i.due) = (v.lane, v.kind, v.brief, v.due);
                                if i.draft.is_empty() {
                                    i.draft = v.draft;
                                }
                                if i.lane == Lane::Focus {
                                    let who = if i.name.is_empty() {
                                        i.addr.clone()
                                    } else {
                                        i.name.clone()
                                    };
                                    let what = if i.brief.is_empty() {
                                        i.subject.clone()
                                    } else {
                                        i.brief.clone()
                                    };
                                    news.lock()
                                        .unwrap_or_else(|p| p.into_inner())
                                        .push((who, what));
                                }
                            }
                        }
                        g.save(a);
                        drop(g);
                        set("sorting", None);
                    });
                }
            });
        }
    }
    if quiet || lock(e).looking || news.is_empty() {
        // Someone is looking (or nothing needs them): no notification.
    } else {
        let (title, body) = match &news[..] {
            [(who, what)] => (format!("Mail · {who}"), what.clone()),
            _ => (
                format!("Mail · {} need you", news.len()),
                news.iter()
                    .map(|n| n.0.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        };
        let _ = Command::new("notify-send")
            .args(["-a", "Mail", "-i", "mail-unread", &title, &body])
            .status();
    }
    match err.is_empty() {
        true => Ok(()),
        false => Err(err.join("; ")),
    }
}

/// New messages from the server into the store; gone ones out.
fn fetch(e: &Shared, ses: &mut HashMap<usize, Imap>, a: usize) -> Res<()> {
    let acct = lock(e).accts[a].clone();
    let i = match ses.entry(a) {
        Entry::Occupied(o) => o.into_mut(),
        Entry::Vacant(v) => v.insert(connect(&acct)?),
    };
    let validity = i.inbox()?;
    let first = {
        let mut g = lock(e);
        let b = &mut g.boxes[a];
        if b.validity != validity {
            b.items.clear();
            b.validity = validity;
        }
        b.items.is_empty() && b.archive.is_empty()
    };
    if lock(e).boxes[a].archive.is_empty() {
        let (arch, sent) = i.special();
        i.inbox()?;
        let mut g = lock(e);
        (g.boxes[a].archive, g.boxes[a].sent) = (arch, sent);
    }
    let mut uids = i.since(&mime::imap_date(now() - DAYS * 86400))?;
    uids.sort_unstable_by(|x, y| y.cmp(x));
    let new: Vec<u32> = {
        let mut g = lock(e);
        let gone = g.gone.clone();
        let b = &mut g.boxes[a];
        // Archived or deleted elsewhere: gone here too.
        b.items
            .retain(|it| uids.contains(&it.uid) || gone.contains(&(a, it.uid)));
        uids.iter()
            .copied()
            .filter(|u| !b.items.iter().any(|it| it.uid == *u))
            .take(300)
            .collect()
    };
    let mut unread = 0;
    for chunk in new.chunks(25) {
        let got = i.fetch(chunk)?;
        let mut g = lock(e);
        for (uid, seen, raw) in got {
            let m = mime::parse(&raw);
            store::keep_text(&acct.addr, uid, &m.text);
            let fresh = !first || !seen && unread < FIRST;
            unread += usize::from(fresh && first);
            g.boxes[a].items.push(Item {
                uid,
                date: if m.date > 0 { m.date } else { now() },
                name: m.name,
                addr: m.addr,
                reply_to: m.reply_to,
                to: m.to,
                cc: m.cc,
                subject: m.subject,
                msgid: m.id,
                refs: m.refs,
                bulk: m.bulk,
                atts: m.atts,
                seen,
                lane: if fresh { Lane::New } else { Lane::Filed },
                kind: if fresh {
                    String::new()
                } else {
                    "earlier".into()
                },
                ..Default::default()
            });
        }
        g.boxes[a].items.sort_by_key(|it| -it.date);
        g.save(a);
    }
    Ok(())
}
