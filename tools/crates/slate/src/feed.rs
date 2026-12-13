//! `slate --feed`: the companion tab, through deck's feed (one line per message each
//! way, while the tab is open). Out, on start and on every change to the Desktop
//! folder, the layout or the workspaces:
//! `{"items":[[name,label,kind,glyph,col,row],..],"cols":c,"rows":r,"ws":[[name,windows,free],..],"on":name}`
//! (kind 0 folder, 1 shortcut, 2 file; glyph a code point of the kit's typeface).
//! In: `open <name>` opens it on the desktop, `free <workspace>` frees or tiles a
//! workspace, `put <offset>\t<name>\t<base64>` writes part of a file sent from the
//! device (offset 0 starts it), `done <name>` puts it on the desktop.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::inotify;

use crate::items::{self, Grid, Layout};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub fn run() -> Res<()> {
    let dir = items::dir();
    let cfg = items::cfg();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(&cfg);
    let ino = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
    use inotify::WatchFlags as W;
    for d in [&dir, &cfg] {
        inotify::add_watch(
            &ino,
            d,
            W::CREATE | W::DELETE | W::MOVED_FROM | W::MOVED_TO | W::CLOSE_WRITE,
        )?;
    }
    let mut events = hypr_events();
    let stdin = std::io::stdin();
    rustix::io::ioctl_fionbio(&stdin, true)?;
    let (mut line, mut last) = (Vec::new(), String::new());
    let mut out = std::io::stdout();
    loop {
        let f = frame(&dir);
        if f != last {
            writeln!(out, "{f}")?;
            out.flush()?;
            last = f;
        }
        let mut fds = vec![
            PollFd::new(&stdin, PollFlags::IN),
            PollFd::new(&ino, PollFlags::IN),
        ];
        if let Some(e) = &events {
            fds.push(PollFd::new(e, PollFlags::IN));
        }
        match poll(&mut fds, None) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
        let mut b = [0u8; 65536];
        while rustix::io::read(&ino, &mut b).is_ok_and(|n| n > 0) {}
        if let Some(e) = &mut events {
            match e.read(&mut b) {
                Ok(0) => events = None,
                Ok(_) => while e.read(&mut b).is_ok_and(|n| n > 0) {},
                Err(_) => {}
            }
        }
        loop {
            match stdin.lock().read_until(b'\n', &mut line) {
                Ok(0) => return Ok(()), // the tab closed
                Ok(_) if line.ends_with(b"\n") => {
                    command(&dir, String::from_utf8_lossy(&line).trim_end());
                    line.clear();
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Hyprland's event socket, to send the workspaces again when they change.
fn hypr_events() -> Option<UnixStream> {
    let rt = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("hypr");
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let s = UnixStream::connect(rt.join(sig).join(".socket2.sock")).ok()?;
    s.set_nonblocking(true).ok()?;
    Some(s)
}

fn frame(dir: &Path) -> String {
    let mut v = items::scan(dir);
    let layout = Layout::load();
    items::place(&mut v, &layout.at, Grid { cols: 64, rows: 16 });
    let (cols, rows) = v.iter().fold((1, 1), |(c, r), i| {
        (c.max(i.cell.0 + 1), r.max(i.cell.1 + 1))
    });
    let items: Vec<String> = v
        .iter()
        .map(|i| {
            format!(
                "[{},{},{},{},{},{}]",
                dial::js(&i.name),
                dial::js(&i.label),
                i.kind as u8,
                i.glyph as u32,
                i.cell.0,
                i.cell.1
            )
        })
        .collect();
    let free = fs::read_to_string(items::cfg().join("free")).unwrap_or_default();
    let free: Vec<&str> = free.lines().collect();
    let ws: Vec<serde_json::Value> = dial::hypr("j/workspaces")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut ws: Vec<(i64, String, i64)> = ws
        .iter()
        .filter_map(|w| {
            let name = w["name"].as_str()?;
            let id = w["id"].as_i64().filter(|&i| i > 0)?;
            Some((id, name.to_owned(), w["windows"].as_i64().unwrap_or(0)))
        })
        .collect();
    ws.sort();
    let on = dial::hypr("j/activeworkspace")
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|w| Some(w["name"].as_str()?.to_owned()))
        .unwrap_or_default();
    let ws: Vec<String> = ws
        .iter()
        .map(|(_, n, w)| format!("[{},{w},{}]", dial::js(n), free.contains(&n.as_str())))
        .collect();
    format!(
        r#"{{"items":[{}],"cols":{cols},"rows":{rows},"ws":[{}],"on":{}}}"#,
        items.join(","),
        ws.join(","),
        dial::js(&on)
    )
}

/// A name sent from the device, as a plain file name on the desktop.
fn clean(name: &str) -> Option<&str> {
    let n = name.trim();
    (!n.is_empty() && !n.starts_with('.') && !n.contains('/') && n.len() < 256).then_some(n)
}

fn part(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!(".{name}.part"))
}

fn command(dir: &Path, l: &str) {
    let (k, v) = l.split_once(' ').unwrap_or((l, ""));
    match k {
        "open" => {
            if let Some(it) = items::scan(dir).into_iter().find(|i| i.name == v) {
                items::open(dir, &it, &[]);
            }
        }
        "free" if !v.is_empty() && !v.contains(['"', '\\', '\n']) => {
            let _ = dial::hypr(&format!("eval Slate.toggle(\"{v}\")"));
        }
        "put" => {
            let mut p = v.splitn(3, '\t');
            let (Some(off), Some(name), Some(data)) =
                (p.next(), p.next().and_then(clean), p.next())
            else {
                return;
            };
            let Ok(off) = off.parse::<u64>() else { return };
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(off == 0)
                .open(part(dir, name));
            if let Ok(mut f) = f {
                let _ = f
                    .seek(SeekFrom::Start(off))
                    .and_then(|_| f.write_all(&ink::b64::dec(data.as_bytes())));
            }
        }
        "done" => {
            if let Some(name) = clean(v) {
                let _ = fs::rename(part(dir, name), items::free_name(dir, name));
            }
        }
        _ => {}
    }
}
