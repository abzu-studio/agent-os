//! `trellis`: Agent OS's graph view of your files. Folders and files are nodes
//! linked to the folder they are in, laid out by a force simulation you can drag,
//! pan and zoom; shares on the network (SMB, SFTP, WebDAV, FTP), found by mDNS or
//! saved, hang from the same graph.
//!
//! One binary: the window (no arguments), `--feed` for the companion app's tab,
//! `add`/`remove` for saved shares, `ls`/`find`/`open` for scripts and agents.

mod cfg;
mod graph;
mod mdns;
mod src;
mod ui;
mod win;

use std::io::{BufRead, Read, Write};
use std::process::{Command, ExitCode, Stdio};

use serde_json::json;
use src::{Done, Jobs, Res};

const USAGE: &str = "usage: trellis [command]
  (none)            the window: your files and the network's shares as a graph
  ls <place>        list a folder: a path, or smb://, sftp://, dav://, davs://, ftp:// URL
  open <place>      open a file with its app (a remote one is fetched first)
  find              the shares that answer on the local network (mDNS), as JSON
  shares            saved shares
  add [url]         save a share (in a terminal); its password goes to the keyring
  remove <url>      forget a saved share and its password
  --feed            lines in, JSON lines out, for the companion app's tab
  --preview FILE    render a sample graph to a PPM image";

fn main() -> ExitCode {
    ink::log_panics("trellis");
    let a: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| a.get(i).map_or("", String::as_str);
    let r: Res<()> = match arg(0) {
        "" => win::run().map_err(|e| e.to_string()),
        "ls" => ls(arg(1)),
        "open" => wait_one(|j| j.open(arg(1))),
        "find" => {
            println!("{}", json!(mdns::find()));
            Ok(())
        }
        "shares" => {
            for (n, u) in src::shares() {
                println!("{u}  {n}");
            }
            Ok(())
        }
        "add" => add(arg(1)),
        "remove" => remove(arg(1)),
        "--feed" => feed(),
        "--preview" => {
            win::preview(a.get(1).map_or("trellis.ppm", String::as_str)).map_err(|e| e.to_string())
        }
        "-V" | "--version" => {
            println!("trellis {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    };
    let code = match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("trellis: {e}");
            ExitCode::FAILURE
        }
    };
    // Opened by the window in its own terminal: keep the result on screen.
    if std::env::var_os("TRELLIS_PAUSE").is_some() {
        print!("\nPress Enter to close.");
        let _ = std::io::stdout().flush();
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    code
}

/// Start one job and block until it is done.
fn wait_one(start: impl FnOnce(&mut Jobs)) -> Res<()> {
    let mut j = Jobs::default();
    start(&mut j);
    loop {
        if let Some(d) = j.poll().into_iter().next() {
            return match d {
                Done::Ls(_, r) => r.map(|v| {
                    for i in v {
                        match i.dir {
                            true => println!("{}/", i.name),
                            false => println!("{}\t{}", i.name, ui::bytes(i.size)),
                        }
                    }
                }),
                Done::Got(_, r) => r,
                Done::Found(_) => Ok(()),
            };
        }
        let fds: Vec<_> = j.fds().collect();
        let mut p: Vec<_> = fds
            .iter()
            .map(|f| rustix::event::PollFd::new(f, rustix::event::PollFlags::IN))
            .collect();
        let _ = rustix::event::poll(&mut p, None);
    }
}

fn ls(place: &str) -> Res<()> {
    if place.is_empty() {
        return Err(USAGE.into());
    }
    wait_one(|j| j.ls(place))
}

/// The companion tab's side: `ls <url>`, `open <url>` and `find` in, one JSON
/// object a line out. Started by the companion app while the tab is open.
fn feed() -> Res<()> {
    use rustix::event::{PollFd, PollFlags, poll};
    let out = |v: serde_json::Value| {
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{v}");
        let _ = o.flush();
    };
    let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
    out(json!({"roots": {"host": host.trim(), "places": src::places(), "shares": src::shares()}}));
    let mut j = Jobs::default();
    j.find();
    let (mut buf, mut stdin, mut open) = (Vec::new(), std::io::stdin(), true);
    loop {
        for d in j.poll() {
            out(match d {
                Done::Ls(u, Ok(v)) => {
                    let items: Vec<_> = v.iter().map(|i| json!([i.name, i.dir, i.size])).collect();
                    json!({"ls": u, "items": items})
                }
                Done::Ls(u, Err(e)) => json!({"ls": u, "err": e}),
                Done::Found(f) => json!({"found": f}),
                Done::Got(u, r) => json!({"open": u, "err": r.err()}),
            });
        }
        // Input closed: finish what was asked, then go.
        if !open && j.idle() {
            return Ok(());
        }
        let ready = {
            let fds: Vec<_> = j.fds().collect();
            let mut p = vec![PollFd::new(
                &stdin,
                if open {
                    PollFlags::IN
                } else {
                    PollFlags::empty()
                },
            )];
            p.extend(fds.iter().map(|f| PollFd::new(f, PollFlags::IN)));
            match poll(&mut p, None) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.to_string()),
            }
            open && !p[0].revents().is_empty()
        };
        if !ready {
            continue;
        }
        let mut b = [0; 4096];
        match stdin.read(&mut b) {
            Ok(0) | Err(_) => open = false,
            Ok(n) => buf.extend_from_slice(&b[..n]),
        }
        while let Some(i) = buf.iter().position(|&c| c == b'\n') {
            let l: Vec<u8> = buf.drain(..=i).collect();
            let l = String::from_utf8_lossy(&l);
            let (cmd, arg) = l.trim_end().split_once(' ').unwrap_or((l.trim_end(), ""));
            match cmd {
                "ls" => j.ls(arg),
                "open" => j.open(arg),
                "find" => j.find(),
                _ => {}
            }
        }
    }
}

fn ask(q: &str, default: &str) -> String {
    print!("{q} ");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().lock().read_line(&mut s);
    let s = s.trim();
    if s.is_empty() {
        default.into()
    } else {
        s.into()
    }
}

/// Save a share; a password, typed only into the system's no-echo prompt, goes to the
/// keyring rclone-obscured.
fn add(url: &str) -> Res<()> {
    let mut url = url.to_owned();
    if url.is_empty() {
        println!(
            "Add a share. Examples:\n  smb://nas/            (a Windows or Samba share; the shares are listed)\n  smb://ana@192.168.1.5/photos\n  sftp://me@server/~    (SSH: your keys and ~/.ssh/config work)\n  davs://cloud.example.org/remote.php/dav/files/me   (WebDAV, e.g. Nextcloud)\n  ftp://host/\n"
        );
        url = ask("Address:", "");
    }
    let r = src::remote(&url).ok_or("an address looks like smb://host/share (see trellis add)")?;
    if !["smb", "sftp", "dav", "davs", "ftp"].contains(&r.scheme) {
        return Err(format!(
            "{}:// isn't supported: smb, sftp, dav, davs or ftp",
            r.scheme
        ));
    }
    let (scheme, host, port, path) = (
        r.scheme.to_owned(),
        r.host.to_owned(),
        r.port.to_owned(),
        r.path.to_owned(),
    );
    let mut user = r.user.to_owned();
    if user.is_empty() {
        let hint = if scheme == "sftp" {
            "empty: your SSH login"
        } else {
            "empty: as a guest"
        };
        user = ask(&format!("User name ({hint}):"), "");
    }
    let at = if user.is_empty() {
        String::new()
    } else {
        format!("{user}@")
    };
    let colon = if port.is_empty() { "" } else { ":" };
    let path = if path.is_empty() && scheme == "sftp" {
        "/~".into()
    } else if path.is_empty() {
        "/".into()
    } else {
        path
    };
    let url = format!("{scheme}://{at}{host}{colon}{port}{path}");
    let name = ask(&format!("Name [{host}]:"), &host);
    let pw_q = if scheme == "sftp" {
        "Password (Enter for none: SSH keys):"
    } else {
        "Password (Enter for none):"
    };
    let o = Command::new("systemd-ask-password")
        .args(["--emoji=no", "--timeout=0", pw_q])
        .stdin(Stdio::inherit())
        .output()
        .map_err(|e| format!("systemd-ask-password: {e}"))?;
    let pw = String::from_utf8_lossy(&o.stdout)
        .trim_end_matches('\n')
        .to_owned();
    if !pw.is_empty() {
        let mut c = Command::new("rclone")
            .args(["obscure", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("rclone: {e}"))?;
        c.stdin
            .take()
            .ok_or("rclone")?
            .write_all(pw.as_bytes())
            .map_err(|e| e.to_string())?;
        let ob = c.wait_with_output().map_err(|e| e.to_string())?;
        let ob = String::from_utf8_lossy(&ob.stdout).trim().to_owned();
        src::secret(&src::root(&url), Some(&ob))
            .ok_or("could not keep the password (is the keyring unlocked?)")?;
    }
    let mut v = src::shares();
    v.retain(|s| s.1 != url);
    v.push((name, url.clone()));
    src::save_shares(&v).map_err(|e| e.to_string())?;
    println!("Saved. Checking it…");
    ls(&url).map(|()| println!("\n{url} works; it is under Network in Trellis."))
}

fn remove(url: &str) -> Res<()> {
    let mut v = src::shares();
    let n = v.len();
    v.retain(|s| s.1 != url && s.0 != url);
    if v.len() == n {
        return Err(format!("no saved share {url}"));
    }
    src::save_shares(&v).map_err(|e| e.to_string())?;
    let _ = Command::new("secret-tool")
        .args(["clear", "trellis", &src::root(url)])
        .status();
    Ok(())
}
