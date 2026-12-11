//! What the palette finds and how it runs it: apps (.desktop files), open
//! windows, Agent OS settings, keybinds, files, and "ask your agent". Plain std,
//! no Wayland: `aospal --list` and `--run` (the companion app) use it too.
//!
//! An item's id says how to run it, so a list printed once can be run later:
//! `a:<Exec>`, `t:<Exec>` (in a terminal), `l:<Lua dispatch>`, `w:<address>`,
//! `k:<modmask>:<key>`, `f:<path>`, `c:<question>`.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    App,
    Window,
    Setting,
    Key,
    File,
    /// A question for your AI agent (aosagent).
    Agent,
}

/// The filter tabs, in Tab order. `None` is everything.
pub const TABS: [(Option<Kind>, &str); 6] = [
    (None, "All"),
    (Some(Kind::App), "Apps"),
    (Some(Kind::Window), "Windows"),
    (Some(Kind::Setting), "Settings"),
    (Some(Kind::Key), "Keys"),
    (Some(Kind::File), "Files"),
];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::App => "App",
            Kind::Window => "Window",
            Kind::Setting => "Setting",
            Kind::Key => "Keybind",
            Kind::File => "File",
            Kind::Agent => "Agent",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub title: String,
    /// Shown dimmer after the title: the app's description, a window's app,
    /// a file's folder.
    pub sub: String,
    /// Matched too, weaker than the title (keywords, generic names).
    pub extra: String,
    /// A keybind's combo ("Super + K"), shown on the right.
    pub hint: String,
    pub id: String,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

fn repo() -> PathBuf {
    home().join(".config/agent-os/repo")
}

/// Everything but files (those are searched per query).
pub fn all() -> Vec<Item> {
    let mut v = windows();
    v.extend(apps());
    v.extend(settings());
    v.extend(keys());
    v
}

// ---- apps ----

/// Desktop entries, user dirs first (an id found twice keeps the first).
pub fn apps() -> Vec<Item> {
    let data = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join(".local/share"));
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let desk = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Hyprland".into());
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for d in std::iter::once(data).chain(dirs.split(':').map(PathBuf::from)) {
        let Ok(rd) = fs::read_dir(d.join("applications")) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().ends_with(".desktop") || seen.contains(&name) {
                continue;
            }
            seen.push(name);
            if let Some(i) = fs::read_to_string(e.path())
                .ok()
                .and_then(|t| entry(&t, &desk))
            {
                out.push(i);
            }
        }
    }
    out.sort_by_cached_key(|i| i.title.to_lowercase());
    out
}

/// One `.desktop` file's `[Desktop Entry]`, if it is a shown application.
fn entry(text: &str, desk: &str) -> Option<Item> {
    let (mut name, mut generic, mut comment, mut exec, mut kw) = ("", "", "", "", "");
    let mut term = false;
    let mut inside = false;
    for l in text.lines() {
        if l.starts_with('[') {
            if inside {
                break;
            }
            inside = l == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = l.split_once('=').filter(|_| inside) else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "Type" if v != "Application" => return None,
            "NoDisplay" | "Hidden" if v == "true" => return None,
            "OnlyShowIn" if !v.split(';').any(|d| desk.split(':').any(|x| x == d)) => {
                return None;
            }
            "NotShowIn" if v.split(';').any(|d| desk.split(':').any(|x| x == d)) => return None,
            "TryExec" if !on_path(v) => return None,
            "Name" => name = v,
            "GenericName" => generic = v,
            "Comment" => comment = v,
            "Exec" => exec = v,
            "Keywords" => kw = v,
            "Terminal" => term = v == "true",
            _ => {}
        }
    }
    if name.is_empty() || exec.is_empty() {
        return None;
    }
    // Field codes (%f, %U, ...) are dropped: nothing is passed in.
    let mut cmd = String::new();
    let mut it = exec.chars();
    while let Some(c) = it.next() {
        match c {
            '%' => {
                if it.next() == Some('%') {
                    cmd.push('%');
                }
            }
            c => cmd.push(c),
        }
    }
    Some(Item {
        kind: Kind::App,
        title: name.into(),
        sub: if comment.is_empty() { generic } else { comment }.into(),
        extra: format!("{generic} {}", kw.replace(';', " ")),
        hint: String::new(),
        id: format!("{}:{}", if term { 't' } else { 'a' }, cmd.trim()),
    })
}

fn on_path(p: &str) -> bool {
    if p.contains('/') {
        return Path::new(p).exists();
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .chain([home().join(".local/bin")])
            .any(|d| d.join(p).exists())
    })
}

// ---- settings ----

/// Agent OS's own switches, the focused window's, power, and every theme.
pub fn settings() -> Vec<Item> {
    let r = repo().join("scripts");
    let script = |s: &str| format!("a:{}/{s}", r.display());
    let lua = |s: &str| format!("l:{s}");
    let mut v: Vec<(&str, &str, String)> = vec![
        (
            "Settings",
            "Display, sound, network, theme, session, modules",
            "a:aosset".into(),
        ),
        (
            "Display settings",
            "Resolution, refresh rate, scale",
            "a:aosset display".into(),
        ),
        (
            "Sound settings",
            "Output and microphone",
            "a:aosset sound".into(),
        ),
        (
            "Network settings",
            "Wi-Fi and wired",
            "a:aosset network".into(),
        ),
        (
            "Reopen apps at login",
            "Session restore",
            "a:aosset session".into(),
        ),
        (
            "Turn modules on or off",
            "Gaming, 1Password, music…",
            "a:aosset modules".into(),
        ),
        ("Light / dark mode", "Switch now", script("daynight toggle")),
        ("Pick theme", "All themes in a list", script("theme")),
        (
            "Modules",
            "Mixer, Bluetooth and task manager",
            lua(r#"hl.dsp.focus({ workspace = "name:modules" })"#),
        ),
        ("Keybind cheatsheet", "Every shortcut", script("keybinds")),
        (
            "Fullscreen window",
            "Toggle for the focused window",
            lua(r#"hl.dsp.window.fullscreen({ mode = "fullscreen", action = "toggle" })"#),
        ),
        (
            "Float window",
            "Toggle for the focused window",
            lua(r#"hl.dsp.window.float({ action = "toggle" })"#),
        ),
        (
            "Close window",
            "The focused window",
            lua("hl.dsp.window.close()"),
        ),
        ("Suspend", "Power", "a:systemctl suspend".into()),
        ("Restart", "Power", "a:systemctl reboot".into()),
        ("Shut down", "Power", "a:systemctl poweroff".into()),
        ("Log out", "Power", lua("hl.dsp.exit()")),
    ];
    let themes = fs::read_dir(repo().join("themes")).into_iter().flatten();
    let mut names: Vec<String> = themes
        .flatten()
        .filter(|e| e.path().join("colors.toml").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out: Vec<Item> = v
        .drain(..)
        .map(|(t, s, id)| setting(t.into(), s, id))
        .collect();
    // Module airdrop: aosdrop is installed only where it is on.
    if home().join(".local/bin/aosdrop").exists() {
        out.push(setting(
            "AirDrop: receive for 10 minutes".into(),
            "Or turn it off. iPhones, iPads and Macs nearby",
            "a:aosdrop toggle".into(),
        ));
    }
    out.extend(names.into_iter().map(|n| {
        let id = script(&format!("theme {n}"));
        setting(format!("Theme: {}", n.replace('-', " ")), "Theme", id)
    }));
    out
}

fn setting(title: String, sub: &str, id: String) -> Item {
    Item {
        kind: Kind::Setting,
        title,
        sub: sub.into(),
        extra: String::new(),
        hint: String::new(),
        id,
    }
}

// ---- Hyprland: windows and keybinds ----

fn hypr_dir() -> io::Result<PathBuf> {
    let rt = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| format!("/run/user/{}", rustix::process::getuid().as_raw()).into())
        .join("hypr");
    Ok(match std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(s) => rt.join(s),
        None => fs::read_dir(&rt)?
            .flatten()
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .ok_or(io::ErrorKind::NotFound)?
            .path(),
    })
}

/// One request on Hyprland's IPC socket, and its answer.
pub fn hypr(cmd: &str) -> io::Result<String> {
    let mut o = String::new();
    let mut s = UnixStream::connect(hypr_dir()?.join(".socket.sock"))?;
    s.write_all(cmd.as_bytes())?;
    s.read_to_string(&mut o)?;
    Ok(o)
}

/// Open windows, from `j/clients` (one key per line, as Hyprland prints it).
pub fn windows() -> Vec<Item> {
    let j = hypr("j/clients").unwrap_or_default();
    let mut out: Vec<Item> = Vec::new();
    let (mut addr, mut title, mut class) = (String::new(), String::new(), String::new());
    let mut ws = String::new();
    for l in j.lines().map(str::trim) {
        let Some((k, v)) = l.split_once("\": ") else {
            continue;
        };
        let v = v.trim_end_matches(',');
        match k.trim_start_matches('"') {
            "address" => addr = unquote(v),
            "class" => class = unquote(v),
            "title" => title = unquote(v),
            "name" if ws.is_empty() => ws = unquote(v),
            "pid" if !addr.is_empty() => {
                if class != "aospal" {
                    out.push(Item {
                        kind: Kind::Window,
                        title: if title.trim().is_empty() {
                            class.clone()
                        } else {
                            title.trim().into()
                        },
                        sub: format!("{class} · workspace {ws}"),
                        extra: class.clone(),
                        hint: String::new(),
                        id: format!("w:{addr}"),
                    });
                }
                (addr, title, class, ws) = Default::default();
            }
            _ => {}
        }
    }
    out
}

/// A JSON string's value.
fn unquote(v: &str) -> String {
    let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    let Some(v) = v else { return String::new() };
    let mut o = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('n') => o.push(' '),
            Some('t') => o.push(' '),
            Some('u') => {
                let h: String = it.by_ref().take(4).collect();
                o.extend(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32));
            }
            Some(c) => o.push(c),
            None => {}
        }
    }
    o
}

/// Keybinds that have a description and a key (not mouse buttons).
pub fn keys() -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for b in crate::binds::parse(&hypr("binds").unwrap_or_default()) {
        if b.desc.is_empty()
            || b.key.is_empty()
            || b.key.starts_with("mouse")
            || b.key.starts_with("code:")
        {
            continue;
        }
        // A bind with a release half ("hold to talk") lists once.
        let id = format!("k:{}:{}", b.mods, b.key);
        if out.iter().any(|i| i.id == id || i.title == b.desc) {
            continue;
        }
        let mut chips = crate::binds::mod_chips(b.mods);
        chips.push(crate::binds::key_label(&b.key));
        out.push(Item {
            kind: Kind::Key,
            title: b.desc,
            sub: String::new(),
            extra: String::new(),
            hint: chips.join(" + "),
            id,
        });
    }
    out
}

// ---- files ----

/// Recently used files, then the folder being typed (`~/…` or `/…`).
pub fn files(query: &str) -> Vec<Item> {
    if let Some(rest) = query
        .strip_prefix('~')
        .or(query.starts_with('/').then_some(query))
    {
        let p = if query.starts_with('~') {
            home().join(rest.trim_start_matches('/'))
        } else {
            PathBuf::from(rest)
        };
        let (dir, stem) = if query.ends_with('/') {
            (p.as_path(), "")
        } else {
            (
                p.parent().unwrap_or(Path::new("/")),
                p.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            )
        };
        let stem = stem.to_lowercase();
        let mut v: Vec<Item> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with(&stem) && (stem.starts_with('.') || !n.starts_with('.'))
            })
            .map(|e| file(e.path()))
            .collect();
        v.sort_by(|a, b| a.title.cmp(&b.title));
        v.truncate(200);
        return v;
    }
    let x = fs::read_to_string(home().join(".local/share/recently-used.xbel")).unwrap_or_default();
    let mut v: Vec<Item> = Vec::new();
    for href in x.split("href=\"file://").skip(1) {
        let p = PathBuf::from(percent(href.split('"').next().unwrap_or("")));
        if p.exists() && !v.iter().any(|i| i.id[2..] == *p.to_string_lossy()) {
            v.push(file(p));
        }
    }
    // The file appends: newest last.
    v.reverse();
    v.truncate(200);
    v
}

fn file(p: PathBuf) -> Item {
    let dir = p.is_dir();
    let h = home();
    let parent = p.parent().unwrap_or(Path::new("/"));
    let sub = match parent.strip_prefix(&h) {
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => parent.display().to_string(),
    };
    let mut title = p
        .file_name()
        .map_or("/".into(), |n| n.to_string_lossy().into_owned());
    if dir {
        title.push('/');
    }
    Item {
        kind: Kind::File,
        title,
        sub,
        extra: String::new(),
        hint: String::new(),
        id: format!("f:{}", p.display()),
    }
}

fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (
            b[i],
            s.get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok()),
        ) {
            (b'%', Some(c)) => {
                o.push(c);
                i += 3;
            }
            (c, _) => {
                o.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}

/// The fallback row: hand the query to your AI agent, if one is installed.
pub fn ask(q: &str) -> Option<Item> {
    let a = aosagent::active().filter(|a| a.installed())?;
    Some(Item {
        kind: Kind::Agent,
        title: format!("Ask {}", a.label),
        sub: q.into(),
        extra: String::new(),
        hint: a.label.clone(),
        id: format!("c:{q}"),
    })
}

// ---- matching ----

/// How well `q` (lowercase) matches `s`: prefix, then a word start, then
/// anywhere, then the letters in order. None if it doesn't.
fn score(q: &str, s: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    let s = s.to_lowercase();
    if s.starts_with(q) {
        return Some(1000 - s.len() as i32);
    }
    if let Some(i) = s.find(q) {
        let word = !s.as_bytes()[i - 1].is_ascii_alphanumeric();
        return Some(if word { 800 } else { 500 } - i as i32);
    }
    // In order, fewer gaps better.
    let (mut it, mut gaps, mut last) = (s.char_indices(), 0, 0);
    for c in q.chars() {
        let (i, _) = it.by_ref().find(|&(_, x)| x == c)?;
        gaps += (i - last).min(8) as i32;
        last = i + 1;
    }
    Some(200 - gaps * 4)
}

/// Items matching `q` within `tab`, best first; `used` lifts what runs often.
pub fn search<'a>(items: &'a [Item], q: &str, tab: Option<Kind>, used: &History) -> Vec<&'a Item> {
    let q = q.trim().to_lowercase();
    let mut v: Vec<(i32, &Item)> = items
        .iter()
        .filter(|i| tab.is_none_or(|k| i.kind == k))
        .filter_map(|i| {
            let s = score(&q, &i.title)
                .or_else(|| score(&q, &i.extra).map(|s| s / 2 - 100))
                .or_else(|| {
                    (i.kind == Kind::Window)
                        .then(|| score(&q, &i.sub))
                        .flatten()
                })?;
            Some((s + used.boost(&i.id), i))
        })
        .collect();
    // Stable: equal scores keep the source order (windows, apps, settings, keys).
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v.into_iter().map(|(_, i)| i).collect()
}

/// How often each item ran: `~/.local/state/agent-os/palette`, `count<TAB>id`.
#[derive(Default)]
pub struct History(Vec<(u32, String)>);

fn history_file() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state"))
        .join("agent-os/palette")
}

impl History {
    pub fn load() -> Self {
        History(
            fs::read_to_string(history_file())
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let (n, id) = l.split_once('\t')?;
                    Some((n.parse().ok()?, id.into()))
                })
                .collect(),
        )
    }

    fn boost(&self, id: &str) -> i32 {
        self.0
            .iter()
            .find(|e| e.1 == id)
            .map_or(0, |e| 60 * (e.0.min(20) as i32))
    }

    /// Count one more run of `id` (not questions or files: those rarely repeat).
    pub fn bump(id: &str) {
        if id.starts_with(['c', 'f', 'w']) {
            return;
        }
        let mut h = Self::load();
        match h.0.iter_mut().find(|e| e.1 == id) {
            Some(e) => e.0 += 1,
            None => h.0.push((1, id.into())),
        }
        h.0.sort_by_key(|e| std::cmp::Reverse(e.0));
        h.0.truncate(300);
        let f = history_file();
        let _ = fs::create_dir_all(f.parent().unwrap_or(Path::new("/")));
        let s: String = h.0.iter().map(|(n, id)| format!("{n}\t{id}\n")).collect();
        let _ = fs::write(f, s);
    }
}

// ---- running ----

/// A Lua long string, so nothing inside needs escaping.
fn lua_str(s: &str) -> String {
    let mut eq = String::new();
    while s.contains(&format!("]{eq}]")) {
        eq.push('=');
    }
    format!("[{eq}[{s}]{eq}]")
}

/// `'…'` for sh.
fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Run an item by id. Everything starts through Hyprland, so it gets the
/// session's environment and outlives the palette. Keybinds are pressed by
/// the caller (they need a Wayland keyboard); this returns them untouched.
pub fn run(id: &str) -> io::Result<Option<(u32, String)>> {
    History::bump(id);
    let term = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
    let (k, v) = id.split_at(2.min(id.len()));
    let exec = |c: String| hypr(&format!("dispatch hl.dsp.exec_cmd({})", lua_str(&c)));
    match k {
        "a:" => exec(v.into())?,
        "t:" => exec(format!("{term} -e {v}"))?,
        "l:" => hypr(&format!("dispatch {v}"))?,
        "w:" => hypr(&format!(
            "dispatch hl.dsp.focus({{ window = {} }})",
            lua_str(&format!("address:{v}"))
        ))?,
        "f:" => exec(format!("xdg-open {}", sh(v)))?,
        "c:" => exec(format!("aosagent ask {}", sh(v)))?,
        "k:" => {
            let (m, key) = v.split_once(':').unwrap_or(("0", v));
            return Ok(Some((m.parse().unwrap_or(0), key.into())));
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    Ok(None)
}

/// The list as JSON lines, for the companion app: `{"k":"App","t":..,"s":..,"h":..,"id":..}`.
pub fn json(items: &[Item]) -> String {
    let q = |s: &str| {
        let mut o = String::from('"');
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                c if (c as u32) < 0x20 => o.push(' '),
                c => o.push(c),
            }
        }
        o + "\""
    };
    items
        .iter()
        .map(|i| {
            format!(
                "{{\"k\":{},\"t\":{},\"s\":{},\"h\":{},\"id\":{}}}\n",
                q(i.kind.name()),
                q(&i.title),
                q(&i.sub),
                q(&i.hint),
                q(&i.id)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry() {
        let t = "[Desktop Entry]\nType=Application\nName=Files\nComment=Browse\nExec=nautilus --new-window %U\nKeywords=folder;explorer;\n[Desktop Action new]\nName=New\nExec=x\n";
        let i = entry(t, "Hyprland").unwrap();
        assert_eq!(i.title, "Files");
        assert_eq!(i.id, "a:nautilus --new-window");
        assert!(i.extra.contains("explorer"));
        assert!(
            entry(
                "[Desktop Entry]\nName=X\nExec=x\nNoDisplay=true\n",
                "Hyprland"
            )
            .is_none()
        );
        assert!(
            entry(
                "[Desktop Entry]\nName=X\nExec=x\nOnlyShowIn=KDE;\n",
                "Hyprland"
            )
            .is_none()
        );
    }

    #[test]
    fn ranking() {
        let mk = |t: &str| Item {
            kind: Kind::App,
            title: t.into(),
            sub: String::new(),
            extra: String::new(),
            hint: String::new(),
            id: format!("a:{t}"),
        };
        let items = [
            mk("Task Manager"),
            mk("Kitty"),
            mk("Brave"),
            mk("Bluetooth"),
        ];
        let h = History::default();
        let r: Vec<&str> = search(&items, "b", None, &h)
            .iter()
            .map(|i| i.title.as_str())
            .collect();
        assert_eq!(r, ["Brave", "Bluetooth"]);
        assert_eq!(search(&items, "man", None, &h)[0].title, "Task Manager");
        assert_eq!(search(&items, "tmg", None, &h)[0].title, "Task Manager");
        assert!(search(&items, "zz", None, &h).is_empty());
    }

    #[test]
    fn strings() {
        assert_eq!(unquote(r#""a \"b\" é""#), "a \"b\" é");
        assert_eq!(lua_str("x]]y"), "[=[x]]y]=]");
        assert_eq!(sh("it's"), r"'it'\''s'");
        assert_eq!(percent("a%20b"), "a b");
    }
}
