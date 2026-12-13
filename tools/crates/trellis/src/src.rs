//! Where files come from. This machine's folders are read directly; a share on the
//! network (SMB, SFTP, WebDAV, FTP) is listed by rclone, one short child process a
//! folder, and mDNS discovery is a child of our own (`trellis find`). Every slow
//! thing is a child whose pipe the caller polls, so the window never waits on the
//! network, and nothing is left running once a listing is in.
//!
//! A place is a path (`~/docs` expanded) or a URL: `smb://[user@]host[:port]/share/dir`,
//! `sftp://[user@]host[:port]/~/dir` (`/~` is the home folder), `dav://` and `davs://`
//! for WebDAV, `ftp://`. Passwords never sit in a file: `trellis add` keeps them in the
//! keyring (rclone-obscured), under `trellis = scheme://user@host:port`.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub type Res<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// What a finished child brought back.
pub enum Done {
    /// A folder's entries, folders first, by name.
    Ls(String, Res<Vec<Item>>),
    /// Shares that answered on the network: `(name, url)`.
    Found(Vec<(String, String)>),
    /// A remote file fetched into the cache, opened.
    Got(String, Res<()>),
}

enum What {
    Ls(String),
    Find,
    Get(String, PathBuf),
}

struct Job {
    what: What,
    child: Child,
    out: Vec<u8>,
}

#[derive(Default)]
pub struct Jobs {
    run: Vec<Job>,
    ready: Vec<Done>,
    /// Keyring lookups, once a process.
    pass: HashMap<String, Option<String>>,
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn config() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map_or_else(|| home().join(".config"), PathBuf::from)
        .join("trellis")
}

/// A URL's parts; `None` for a local path.
pub struct Remote<'a> {
    pub scheme: &'a str,
    pub user: &'a str,
    pub host: &'a str,
    pub port: &'a str,
    pub path: &'a str,
}

pub fn remote(url: &str) -> Option<Remote<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let (auth, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let (user, hp) = auth.rsplit_once('@').unwrap_or(("", auth));
    let (host, port) = hp.rsplit_once(':').unwrap_or((hp, ""));
    Some(Remote {
        scheme,
        user,
        host,
        port,
        path,
    })
}

/// The part of a URL that one sign-in covers: `scheme://user@host:port`.
pub fn root(url: &str) -> String {
    remote(url).map_or_else(String::new, |r| {
        let at = if r.user.is_empty() { "" } else { "@" };
        let colon = if r.port.is_empty() { "" } else { ":" };
        format!("{}://{}{at}{}{colon}{}", r.scheme, r.user, r.host, r.port)
    })
}

/// The place inside `url` named `name`.
pub fn join(url: &str, name: &str) -> String {
    format!("{}/{name}", url.trim_end_matches('/'))
}

/// An error that a user name and password would fix.
pub fn locked(e: &str) -> bool {
    e.starts_with("Sign in")
}

impl Jobs {
    /// List a folder. A local one is read at once; a remote one starts rclone.
    pub fn ls(&mut self, url: &str) {
        if self.busy(url) {
            return;
        }
        let Some(r) = remote(url) else {
            let res = local(Path::new(url));
            return self.ready.push(Done::Ls(url.into(), res));
        };
        let pass = self.password(url);
        let (mut c, spec) = rclone(&r, pass);
        c.args(["lsjson", "--no-modtime", "--no-mimetype", &spec]);
        self.start(What::Ls(url.into()), c);
    }

    /// Ask the network who shares files (`trellis find`, about 1.5 s).
    pub fn find(&mut self) {
        if self.run.iter().any(|j| matches!(j.what, What::Find)) {
            return;
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| "trellis".into());
        let mut c = Command::new(exe);
        c.arg("find");
        self.start(What::Find, c);
    }

    /// Open a file or folder with its app: a local one at once, a remote file once it
    /// is fetched into `~/.cache/trellis`.
    pub fn open(&mut self, url: &str) {
        let Some(r) = remote(url) else {
            let res = open_local(Path::new(url));
            return self.ready.push(Done::Got(url.into(), res));
        };
        if self.busy(url) {
            return;
        }
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map_or_else(|| home().join(".cache"), PathBuf::from)
            .join("trellis")
            .join(r.host)
            .join(
                r.path
                    .trim_start_matches(['/', '~'])
                    .trim_start_matches('/'),
            );
        let pass = self.password(url);
        let (mut c, spec) = rclone(&r, pass);
        c.arg("copyto").arg(&spec).arg(&cache);
        self.start(What::Get(url.into(), cache), c);
    }

    /// A listing or fetch of `url` is under way.
    pub fn busy(&self, url: &str) -> bool {
        self.run.iter().any(|j| match &j.what {
            What::Ls(u) | What::Get(u, _) => u == url,
            What::Find => false,
        })
    }

    /// Nothing running, nothing waiting to be taken.
    pub fn idle(&self) -> bool {
        self.run.is_empty() && self.ready.is_empty()
    }

    pub fn finding(&self) -> bool {
        self.run.iter().any(|j| matches!(j.what, What::Find))
    }

    /// The pipes to poll(2) for; [`Jobs::poll`] when any is readable.
    pub fn fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.run
            .iter()
            .filter_map(|j| Some(j.child.stdout.as_ref()?.as_fd()))
    }

    /// Something finished already (a local listing): don't wait in poll(2).
    pub fn pending(&self) -> bool {
        !self.ready.is_empty()
    }

    /// Read what the children wrote; what finished.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut b = [0; 65536];
        let mut i = 0;
        while i < self.run.len() {
            let j = &mut self.run[i];
            let eof = loop {
                match j.child.stdout.as_mut().map(|s| s.read(&mut b)) {
                    Some(Ok(0)) | None => break true,
                    Some(Ok(n)) => j.out.extend_from_slice(&b[..n]),
                    Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {}
                    Some(Err(_)) => break false,
                }
            };
            if !eof {
                i += 1;
                continue;
            }
            let mut j = self.run.swap_remove(i);
            let mut err = String::new();
            if let Some(mut e) = j.child.stderr.take() {
                let _ = e.read_to_string(&mut err);
            }
            let ok = j.child.wait().is_ok_and(|s| s.success());
            let e = || problem(&err);
            self.ready.push(match j.what {
                What::Ls(u) => Done::Ls(u, if ok { lsjson(&j.out) } else { Err(e()) }),
                What::Find => Done::Found(serde_json::from_slice(&j.out).unwrap_or_default()),
                What::Get(u, p) => Done::Got(u, if ok { open_local(&p) } else { Err(e()) }),
            });
        }
        std::mem::take(&mut self.ready)
    }

    fn start(&mut self, what: What, mut c: Command) {
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let res = c.spawn().and_then(|child| {
            let fd = child.stdout.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
            rustix::io::ioctl_fionbio(fd, true)?;
            Ok(child)
        });
        match res {
            Ok(child) => self.run.push(Job {
                what,
                child,
                out: Vec::new(),
            }),
            Err(e) => {
                let e = if e.kind() == io::ErrorKind::NotFound {
                    "rclone isn't installed (module trellis installs it)".into()
                } else {
                    e.to_string()
                };
                self.ready.push(match what {
                    What::Ls(u) => Done::Ls(u, Err(e)),
                    What::Find => Done::Found(Vec::new()),
                    What::Get(u, _) => Done::Got(u, Err(e)),
                });
            }
        }
    }

    fn password(&mut self, url: &str) -> Option<String> {
        let k = root(url);
        self.pass
            .entry(k)
            .or_insert_with_key(|k| secret(k, None))
            .clone()
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        for j in &mut self.run {
            let _ = j.child.kill();
            let _ = j.child.wait();
        }
    }
}

fn sort(v: &mut [Item]) {
    v.sort_by_cached_key(|i| (!i.dir, i.name.to_lowercase()));
}

/// A local folder's entries; hidden ones (`.name`) left out.
fn local(p: &Path) -> Res<Vec<Item>> {
    let rd = std::fs::read_dir(p).map_err(|e| e.to_string())?;
    let mut v: Vec<Item> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            // Follows links, so a linked folder opens like one.
            let m = std::fs::metadata(e.path()).ok();
            (!name.starts_with('.')).then(|| Item {
                name,
                dir: m.as_ref().is_some_and(|m| m.is_dir()),
                size: m.map_or(0, |m| m.len()),
            })
        })
        .collect();
    sort(&mut v);
    Ok(v)
}

/// rclone's `lsjson`: `[{"Name":..,"Size":..,"IsDir":..},..]`.
fn lsjson(b: &[u8]) -> Res<Vec<Item>> {
    let v: Vec<serde_json::Value> = serde_json::from_slice(b).map_err(|e| e.to_string())?;
    let mut v: Vec<Item> = v
        .iter()
        .filter_map(|e| {
            let name = e["Name"].as_str()?.to_owned();
            (!name.starts_with('.')).then(|| Item {
                name,
                dir: e["IsDir"].as_bool().unwrap_or(false),
                size: e["Size"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    sort(&mut v);
    Ok(v)
}

/// rclone's last words, short; a refused sign-in said plainly.
fn problem(err: &str) -> String {
    let l = err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("it failed");
    let low = err.to_lowercase();
    let auth = [
        "logon failure",
        "logon_failure",
        "access denied",
        "access_denied",
        "401",
        "unable to authenticate",
        "permission denied (publickey",
        "530 ",
        "login incorrect",
    ];
    if auth.iter().any(|a| low.contains(a)) {
        return "Sign in to open this share: trellis add".into();
    }
    // `2026/12/13 10:00:00 ERROR : path: message` -> the message.
    l.rsplit(" : ")
        .next()
        .unwrap_or(l)
        .trim()
        .chars()
        .take(160)
        .collect()
}

/// rclone for `r`, configured by environment only (no config file), and the remote
/// spec for its path.
fn rclone(r: &Remote, pass: Option<String>) -> (Command, String) {
    let mut c = Command::new("rclone");
    c.args([
        "--config",
        "/dev/null",
        "-q",
        "--contimeout",
        "6s",
        "--timeout",
        "30s",
        "--retries",
        "1",
        "--low-level-retries",
        "1",
    ]);
    let rel = r.path.trim_start_matches('/');
    let set = |c: &mut Command, k: &str, v: &str| {
        if !v.is_empty() {
            c.env(k, v);
        }
    };
    let spec = match r.scheme {
        "sftp" => {
            // `/~/x` is x in the home folder: a path without a leading slash.
            let p = r
                .path
                .strip_prefix("/~")
                .map_or(r.path, |p| p.trim_start_matches('/'));
            if let Some(p) = &pass {
                set(&mut c, "RCLONE_SFTP_HOST", r.host);
                set(&mut c, "RCLONE_SFTP_PORT", r.port);
                set(&mut c, "RCLONE_SFTP_USER", r.user);
                c.env("RCLONE_SFTP_PASS", p);
            } else {
                // The system's ssh: the user's keys, agent, known hosts and config.
                let port = if r.port.is_empty() {
                    String::new()
                } else {
                    format!("-p {} ", r.port)
                };
                let at = if r.user.is_empty() {
                    String::new()
                } else {
                    format!("{}@", r.user)
                };
                let ssh = format!(
                    "ssh -o BatchMode=yes -o ConnectTimeout=6 {port}{at}{}",
                    r.host
                );
                c.env("RCLONE_SFTP_SSH", ssh);
            }
            format!(":sftp:{p}")
        }
        "dav" | "davs" => {
            let http = if r.scheme == "davs" { "https" } else { "http" };
            let colon = if r.port.is_empty() { "" } else { ":" };
            c.env(
                "RCLONE_WEBDAV_URL",
                format!("{http}://{}{colon}{}/", r.host, r.port),
            );
            set(&mut c, "RCLONE_WEBDAV_USER", r.user);
            set(&mut c, "RCLONE_WEBDAV_PASS", pass.as_deref().unwrap_or(""));
            format!(":webdav:{rel}")
        }
        "ftp" => {
            c.env("RCLONE_FTP_HOST", r.host);
            set(&mut c, "RCLONE_FTP_PORT", r.port);
            c.env(
                "RCLONE_FTP_USER",
                if r.user.is_empty() {
                    "anonymous"
                } else {
                    r.user
                },
            );
            set(&mut c, "RCLONE_FTP_PASS", pass.as_deref().unwrap_or(""));
            format!(":ftp:{rel}")
        }
        _ => {
            c.env("RCLONE_SMB_HOST", r.host);
            set(&mut c, "RCLONE_SMB_PORT", r.port);
            c.env(
                "RCLONE_SMB_USER",
                if r.user.is_empty() { "guest" } else { r.user },
            );
            set(&mut c, "RCLONE_SMB_PASS", pass.as_deref().unwrap_or(""));
            format!(":smb:{rel}")
        }
    };
    (c, spec)
}

/// Open with the default app, through Hyprland when it runs, so the app outlives us
/// (and the companion app's service).
pub fn open_local(p: &Path) -> Res<()> {
    let q = format!(
        "xdg-open '{}'",
        p.display().to_string().replace('\'', r"'\''")
    );
    if hypr_exec(&q).is_ok() {
        return Ok(());
    }
    Command::new("setsid")
        .args(["-f", "sh", "-c", &q])
        .stdin(Stdio::null())
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err("could not open it".into())
            }
        })
}

/// `dispatch hl.dsp.exec_cmd(..)` on Hyprland's socket.
fn hypr_exec(cmd: &str) -> io::Result<()> {
    let rt = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?);
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").ok_or(io::ErrorKind::NotFound)?;
    let mut eq = String::new();
    while cmd.contains(&format!("]{eq}]")) {
        eq.push('=');
    }
    let mut s =
        std::os::unix::net::UnixStream::connect(rt.join("hypr").join(sig).join(".socket.sock"))?;
    s.write_all(format!("dispatch hl.dsp.exec_cmd([{eq}[{cmd}]{eq}])").as_bytes())?;
    let mut o = String::new();
    s.read_to_string(&mut o)?;
    Ok(())
}

/// The keyring entry for a sign-in root: read it, or with `value` keep it.
pub fn secret(root: &str, value: Option<&str>) -> Option<String> {
    let mut c = Command::new("secret-tool");
    match value {
        None => c.args(["lookup", "trellis", root]),
        Some(_) => c.args([
            "store",
            "--label",
            &format!("Trellis {root}"),
            "trellis",
            root,
        ]),
    };
    let mut ch = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let (Some(v), Some(mut i)) = (value, ch.stdin.take()) {
        i.write_all(v.as_bytes()).ok()?;
    }
    let o = ch.wait_with_output().ok()?;
    let s = String::from_utf8(o.stdout).ok()?;
    (o.status.success() && (value.is_some() || !s.is_empty())).then_some(s)
}

/// Saved shares (`~/.config/trellis/shares`: `url name` a line).
pub fn shares() -> Vec<(String, String)> {
    std::fs::read_to_string(config().join("shares"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (u, n) = l.split_once(' ').unwrap_or((l, ""));
            let n = if n.trim().is_empty() {
                remote(u).map_or(u, |r| r.host)
            } else {
                n.trim()
            };
            (n.to_owned(), u.to_owned())
        })
        .collect()
}

pub fn save_shares(v: &[(String, String)]) -> io::Result<()> {
    std::fs::create_dir_all(config())?;
    let s: String = v.iter().map(|(n, u)| format!("{u} {n}\n")).collect();
    std::fs::write(config().join("shares"), s)
}

/// Where to start: home, then drives and network folders the system has mounted.
pub fn places() -> Vec<(String, String)> {
    let h = home();
    let mut v = vec![("Home".to_owned(), h.display().to_string())];
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let net = [
        "cifs",
        "smb3",
        "nfs",
        "nfs4",
        "fuse.sshfs",
        "fuse.rclone",
        "davfs",
    ];
    for l in mounts.lines() {
        let mut f = l.split(' ');
        let (Some(_), Some(at), Some(fs)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let at = at.replace("\\040", " ");
        let drive = ["/run/media/", "/media/", "/mnt/"]
            .iter()
            .any(|p| at.starts_with(p));
        if (drive || net.contains(&fs)) && !v.iter().any(|x| x.1 == at) && Path::new(&at) != h {
            let name = at.rsplit('/').next().unwrap_or(&at).to_owned();
            v.push((name, at));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let r = remote("smb://ana@nas:4450/photos/2026").unwrap();
        assert_eq!(
            (r.scheme, r.user, r.host, r.port, r.path),
            ("smb", "ana", "nas", "4450", "/photos/2026")
        );
        assert_eq!(root("smb://ana@nas:4450/photos/2026"), "smb://ana@nas:4450");
        assert_eq!(root("sftp://box/~/x"), "sftp://box");
        assert!(remote("/home/x").is_none());
        assert_eq!(join("smb://nas/", "a"), "smb://nas/a");
        let (_, spec) = rclone(&remote("sftp://box/~/src").unwrap(), None);
        assert_eq!(spec, ":sftp:src");
        let (_, spec) = rclone(&remote("smb://nas/photos/x").unwrap(), None);
        assert_eq!(spec, ":smb:photos/x");
    }

    #[test]
    fn listing() {
        let j = br#"[{"Path":"b","Name":"b","Size":5,"IsDir":false},{"Name":"A","Size":-1,"IsDir":true},{"Name":".h","IsDir":false}]"#;
        let v = lsjson(j).unwrap();
        assert_eq!(
            v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["A", "b"]
        );
        assert!(v[0].dir && v[1].size == 5);
        assert!(locked(&problem(
            "ERROR : : couldn't connect: STATUS_LOGON_FAILURE"
        )));
        assert_eq!(
            problem("2026/12/13 10:00:00 ERROR : x: directory not found"),
            "x: directory not found"
        );
    }
}
