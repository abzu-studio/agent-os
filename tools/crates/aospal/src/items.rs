//! What the palette finds and how it runs it: apps (.desktop files), open
//! windows, Agent OS settings, modules and snapshots, keybinds, files, the
//! clipboard history, and "ask your agent". No Wayland: `aospal --list`,
//! `--detail` and `--run` (the companion app) use it too.
//!
//! An item's id says how to run it, so a list printed once can be run later:
//! `a:<Exec>`, `t:<Exec>` (in a terminal), `l:<Lua dispatch>`, `w:<address>`,
//! `x:<address>` (close it), `k:<modmask>:<key>`, `f:<path>`, `o:<path>` (its
//! folder), `p:<clip>` / `P:<clip>` (copy / forget a clipboard entry),
//! `=:<text>` (copy), `s:<snapshot>`, `m:<module>`, `c:<question>` and
//! `C:<folder><TAB><question>` (ask your agent there).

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
    /// A clipboard history entry (aosclip).
    Clip,
    /// A sum or a conversion typed into the box.
    Calc,
    /// A question for your AI agent (aosagent).
    Agent,
}

/// The filter tabs, in Tab order. `None` is everything.
pub const TABS: [(Option<Kind>, &str); 7] = [
    (None, "All"),
    (Some(Kind::App), "Apps"),
    (Some(Kind::Window), "Windows"),
    (Some(Kind::Setting), "Settings"),
    (Some(Kind::Key), "Keys"),
    (Some(Kind::File), "Files"),
    (Some(Kind::Clip), "Clips"),
];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::App => "App",
            Kind::Window => "Window",
            Kind::Setting => "Setting",
            Kind::Key => "Keybind",
            Kind::File => "File",
            Kind::Clip => "Clip",
            Kind::Calc => "Calc",
            Kind::Agent => "Agent",
        }
    }

    /// The three-letter tag at the start of a row.
    pub fn tag(self) -> &'static str {
        match self {
            Kind::App => "APP",
            Kind::Window => "WIN",
            Kind::Setting => "SET",
            Kind::Key => "KEY",
            Kind::File => "FILE",
            Kind::Clip => "CLIP",
            Kind::Calc => "=",
            Kind::Agent => "AI",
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
    /// A keybind's combo ("Super + K") or a module's ON/OFF, shown on the right.
    pub hint: String,
    pub id: String,
    /// Which characters of the title the query matched (bit n = char n).
    pub hit: u64,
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
    v.extend(clips());
    v
}

/// An item with nothing matched yet.
pub fn item(kind: Kind, title: String, sub: String, hint: String, id: String) -> Item {
    Item {
        kind,
        title,
        sub,
        extra: String::new(),
        hint,
        id,
        hit: 0,
    }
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
        hit: 0,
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
            "Accessibility settings",
            "Text size, contrast, motion, colours, screen reader",
            "a:aosset accessibility".into(),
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
    out.extend(modules());
    out.extend(snapshots());
    out
}

fn setting(title: String, sub: &str, id: String) -> Item {
    item(Kind::Setting, title, sub.into(), String::new(), id)
}

/// The optional modules (dotfiles/modules.txt), ON when installed here.
fn modules() -> Vec<Item> {
    let on = fs::read_to_string(home().join(".config/agent-os/layers")).unwrap_or_default();
    let on: Vec<&str> = on.split_whitespace().collect();
    fs::read_to_string(repo().join("dotfiles/modules.txt"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(char::is_whitespace))
        .map(|(n, d)| {
            let hint = if on.contains(&n) { "ON" } else { "OFF" };
            item(
                Kind::Setting,
                format!("Module: {n}"),
                d.trim().into(),
                hint.into(),
                format!("m:{n}"),
            )
        })
        .collect()
}

/// System snapshots (scripts/snapshots: snapper's `/.snapshots/N/info.xml`),
/// newest first, and taking one now.
fn snapshots() -> Vec<Item> {
    let Ok(rd) = fs::read_dir("/.snapshots") else {
        return Vec::new();
    };
    let mut v: Vec<(u32, Item)> = rd
        .flatten()
        .filter_map(|e| {
            let x = fs::read_to_string(e.path().join("info.xml")).ok()?;
            let n: u32 = tag(&x, "num")?.parse().ok()?;
            let desc = tag(&x, "description").unwrap_or_default();
            let date = tag(&x, "date").unwrap_or_default();
            let sub = format!(
                "{} UTC · {}",
                date.get(..16).unwrap_or(date),
                tag(&x, "type")?
            );
            let title = format!("Snapshot {n}: {}", if desc.is_empty() { "-" } else { desc });
            Some((
                n,
                item(Kind::Setting, title, sub, String::new(), format!("s:{n}")),
            ))
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = vec![setting(
        "Take a snapshot now".into(),
        "Snapshots: the system as it is, bootable from the menu",
        "a:snapper -c root create -c number -d Palette".into(),
    )];
    out.extend(v.into_iter().map(|e| e.1));
    out
}

/// The text of `<name>…</name>` in a small XML file.
fn tag<'a>(x: &'a str, name: &str) -> Option<&'a str> {
    let a = x.find(&format!("<{name}>"))? + name.len() + 2;
    Some(&x[a..a + x[a..].find('<')?])
}

// ---- the clipboard ----

/// The clipboard history, newest first: text on one line, or what an image is.
pub fn clips() -> Vec<Item> {
    let h = aosclip::History::default();
    h.list()
        .into_iter()
        .take(60)
        .filter_map(|e| {
            let head = h.head(&e.id, 4096).ok()?;
            Some(item(
                Kind::Clip,
                aosclip::preview(&head, 90),
                format!("{} · {}", ago(e.at), size(e.len)),
                String::new(),
                format!("p:{}", e.id),
            ))
        })
        .collect()
}

/// "4 min ago", "2 h ago", "3 d ago".
pub fn ago(t: std::time::SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86400),
    }
}

/// "812 B", "4.2 KB", "1.3 MB".
pub fn size(n: u64) -> String {
    match n {
        0..1000 => format!("{n} B"),
        1000..1_000_000 => format!("{:.1} KB", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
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

/// Hyprland's windows (`j/clients`).
pub fn clients() -> Vec<serde_json::Value> {
    serde_json::from_str(&hypr("j/clients").unwrap_or_default()).unwrap_or_default()
}

/// Open windows, the palette's own left out.
pub fn windows() -> Vec<Item> {
    clients()
        .iter()
        .filter(|w| w["class"] != "aospal")
        .map(|w| {
            let s = |k: &str| w[k].as_str().unwrap_or_default().trim();
            let ws = w["workspace"]["name"].as_str().unwrap_or_default();
            let title = if s("title").is_empty() {
                s("class")
            } else {
                s("title")
            };
            let mut i = item(
                Kind::Window,
                title.into(),
                format!("{} · workspace {ws}", s("class")),
                String::new(),
                format!("w:{}", s("address")),
            );
            i.extra = s("class").into();
            i
        })
        .collect()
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
        out.push(item(
            Kind::Key,
            b.desc,
            String::new(),
            chips.join(" + "),
            id,
        ));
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
    item(
        Kind::File,
        title,
        sub,
        String::new(),
        format!("f:{}", p.display()),
    )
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
    Some(item(
        Kind::Agent,
        format!("Ask {}", a.label),
        q.into(),
        a.label.clone(),
        format!("c:{q}"),
    ))
}

// ---- matching ----

/// `q` (lowercase) against `s`, fuzzily: its letters in order, scored as a
/// person reads a match. Runs of letters, word starts ("tm" = Task Manager) and
/// the very start score most; skipped letters cost a little, long names a
/// little. The score and which characters matched (bit n = char n, first 64).
pub fn fuzzy(q: &str, s: &str) -> Option<(i32, u64)> {
    const HIT: i32 = 16;
    const RUN: i32 = 18;
    let q: Vec<char> = q.chars().collect();
    let o: Vec<char> = s.chars().collect();
    let l: Vec<char> = o
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let (m, n) = (q.len(), l.len());
    if m == 0 {
        return Some((0, 0));
    }
    if m > n {
        return None;
    }
    // What starting a match at char j is worth: the start, a word start, a
    // capital after a small letter.
    let bonus = |j: usize| -> i32 {
        if j == 0 {
            return 24;
        }
        let (p, c) = (o[j - 1], o[j]);
        if !p.is_alphanumeric() {
            12
        } else if p.is_lowercase() && c.is_uppercase() {
            10
        } else {
            0
        }
    };
    // best[i][j]: q[..=i] matched with q[i] on s[j]; from[i][j] where q[i-1] was.
    let mut best = vec![i32::MIN; m * n];
    let mut from = vec![0u16; m * n];
    for i in 0..m {
        // The best q[i-1] at k <= j-2 (a gap), less one per skipped char.
        let mut gap = (i32::MIN, 0usize);
        for j in i..n {
            if i > 0 && j >= 2 && best[(i - 1) * n + j - 2] > i32::MIN {
                let k = j - 2;
                let v = best[(i - 1) * n + k] + k as i32;
                if v > gap.0 {
                    gap = (v, k);
                }
            }
            if l[j] != q[i] {
                continue;
            }
            let here = HIT + bonus(j);
            let (v, k) = if i == 0 {
                (here - (j as i32).min(15), 0)
            } else {
                let run = best[(i - 1) * n + j - 1];
                let run = (run > i32::MIN).then(|| run + RUN + here);
                let skip = (gap.0 > i32::MIN).then(|| gap.0 - (j as i32 - 1) + here);
                match (run, skip) {
                    (Some(r), Some(s)) if s > r => (s, gap.1),
                    (Some(r), _) => (r, j - 1),
                    (None, Some(s)) => (s, gap.1),
                    (None, None) => continue,
                }
            };
            best[i * n + j] = v;
            from[i * n + j] = k as u16;
        }
    }
    let (mut j, score) = (0..n)
        .map(|j| (j, best[(m - 1) * n + j]))
        .max_by_key(|e| e.1)
        .filter(|e| e.1 > i32::MIN)?;
    let mut hit = 0u64;
    for i in (0..m).rev() {
        hit |= 1u64.checked_shl(j as u32).unwrap_or(0);
        j = from[i * n + j] as usize;
    }
    Some((score - n as i32 / 3, hit))
}

/// Items matching `q` within `tab`, best first, the matched title characters
/// marked. `used` lifts what you run often, and what you picked for this query.
pub fn search(items: &[Item], q: &str, tab: Option<Kind>, used: &History) -> Vec<Item> {
    let q = q.trim().to_lowercase();
    let mut v: Vec<(i32, Item)> = items
        .iter()
        .filter(|i| tab.is_none_or(|k| i.kind == k))
        .filter_map(|i| {
            // Keywords, a window's app, a file's folder: the words as typed.
            let weak = |t: &str| {
                let hit = t.to_lowercase().contains(&q);
                hit.then(|| fuzzy(&q, t).map(|s| (s.0 / 2 - 20, 0)))
                    .flatten()
            };
            let sub = matches!(i.kind, Kind::Window | Kind::Clip | Kind::File);
            let (s, hit) = fuzzy(&q, &i.title)
                .or_else(|| weak(&i.extra))
                .or_else(|| sub.then(|| weak(&i.sub)).flatten())?;
            let mut i = i.clone();
            i.hit = hit;
            Some((s + used.boost(&i.id, &q), i))
        })
        .collect();
    // Stable: equal scores keep the source order (windows, apps, settings, keys).
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v.into_iter().map(|e| e.1).collect()
}

/// What ran, how often and when, and from which queries:
/// `~/.local/state/agent-os/palette`, `count<TAB>last<TAB>queries<TAB>id`
/// (queries comma-separated, newest first). Two-field lines are the old
/// `count<TAB>id`.
#[derive(Default)]
pub struct History(Vec<Use>);

pub struct Use {
    pub n: u32,
    /// Unix seconds.
    pub last: u64,
    qs: String,
    id: String,
}

fn history_file() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state"))
        .join("agent-os/palette")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl History {
    pub fn load() -> Self {
        History(
            fs::read_to_string(history_file())
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.splitn(4, '\t').collect();
                    let (n, last, qs, id) = match f[..] {
                        [n, id] => (n, "0", "", id),
                        [n, last, qs, id] => (n, last, qs, id),
                        _ => return None,
                    };
                    Some(Use {
                        n: n.parse().ok()?,
                        last: last.parse().unwrap_or(0),
                        qs: qs.into(),
                        id: id.into(),
                    })
                })
                .collect(),
        )
    }

    /// Files opened from the palette, most used first, that still exist: the
    /// recent files where no app keeps `recently-used.xbel`.
    pub fn files(&self) -> Vec<Item> {
        self.0
            .iter()
            .filter_map(|e| e.id.strip_prefix("f:"))
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .map(file)
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<&Use> {
        self.0.iter().find(|e| e.id == id)
    }

    /// Frecency (runs, weighted by how recent the last was), and much more for
    /// an item picked before from this query or one it starts.
    fn boost(&self, id: &str, q: &str) -> i32 {
        let Some(e) = self.get(id) else { return 0 };
        let w = match now().saturating_sub(e.last) {
            0..3600 => 4.0,
            3600..86400 => 2.0,
            86400..604800 => 1.0,
            _ => 0.5,
        };
        let f = ((e.n.min(30) as f32 * w).sqrt() * 30.0) as i32;
        let picked =
            e.qs.split(',')
                .filter(|p| !q.is_empty() && p.starts_with(q))
                .map(|p| if p == q { 400 } else { 200 })
                .max()
                .unwrap_or(0);
        f + picked
    }

    /// One more run of `id`, picked from `q` (not questions, closes or copies of
    /// a sum: those don't repeat).
    pub fn bump(id: &str, q: &str) {
        if id.starts_with(['c', 'C', 'w', 'x', 'P', '=']) {
            return;
        }
        let mut h = Self::load();
        let at = h.0.iter().position(|e| e.id == id).unwrap_or_else(|| {
            h.0.push(Use {
                n: 0,
                last: 0,
                qs: String::new(),
                id: id.into(),
            });
            h.0.len() - 1
        });
        let e = &mut h.0[at];
        e.n += 1;
        e.last = now();
        let q = q.trim().to_lowercase().replace([',', '\t', '\n'], " ");
        if !q.is_empty() && q.len() <= 24 {
            let mut qs: Vec<&str> = vec![&q];
            qs.extend(e.qs.split(',').filter(|p| !p.is_empty() && *p != q).take(3));
            e.qs = qs.join(",");
        }
        h.0.sort_by_key(|e| std::cmp::Reverse(e.n));
        h.0.truncate(300);
        let f = history_file();
        let _ = fs::create_dir_all(f.parent().unwrap_or(Path::new("/")));
        let s: String =
            h.0.iter()
                .map(|e| format!("{}\t{}\t{}\t{}\n", e.n, e.last, e.qs, e.id))
                .collect();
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

/// Run an item by id, picked from the query `q` (learnt for next time).
/// Everything starts through Hyprland, so it gets the session's environment
/// and outlives the palette. Keybinds are pressed by the caller (they need a
/// Wayland keyboard); this returns them untouched.
pub fn run(id: &str, q: &str) -> io::Result<Option<(u32, String)>> {
    History::bump(id, q);
    let term = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
    let (k, v) = id.split_at(2.min(id.len()));
    let exec = |c: String| hypr(&format!("dispatch hl.dsp.exec_cmd({})", lua_str(&c)));
    let win = |v: &str| lua_str(&format!("address:{v}"));
    match k {
        "a:" => exec(v.into())?,
        "t:" => exec(format!("{term} -e {v}"))?,
        "l:" => hypr(&format!("dispatch {v}"))?,
        "w:" => hypr(&format!("dispatch hl.dsp.focus({{ window = {} }})", win(v)))?,
        "x:" => hypr(&format!(
            "dispatch hl.dsp.window.close({{ window = {} }})",
            win(v)
        ))?,
        "f:" => exec(format!("xdg-open {}", sh(v)))?,
        "o:" => {
            let p = Path::new(v);
            let dir = if p.is_dir() {
                p
            } else {
                p.parent().unwrap_or(p)
            };
            exec(format!("xdg-open {}", sh(&dir.to_string_lossy())))?
        }
        "p:" => exec(format!("aosclip copy {}", sh(v)))?,
        "P:" => {
            aosclip::History::default().delete(v)?;
            String::new()
        }
        "=:" => exec(format!("wl-copy -- {}", sh(v)))?,
        "s:" => exec(format!(
            "{term} --hold -e snapper -c root status {}..0",
            v.parse::<u32>().map_err(|_| io::ErrorKind::InvalidInput)?
        ))?,
        "m:" => exec("aosset modules".into())?,
        "c:" => exec(format!("aosagent ask {}", sh(v)))?,
        "C:" => {
            let (dir, q) = v.split_once('\t').unwrap_or(("", v));
            exec(format!("aosagent ask --dir {} {}", sh(dir), sh(q)))?
        }
        "k:" => {
            let (m, key) = v.split_once(':').unwrap_or(("0", v));
            return Ok(Some((m.parse().unwrap_or(0), key.into())));
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    Ok(None)
}

/// The id that asks your agent `q` about `it`: in its folder when it has one,
/// with what it is after the question.
pub fn ask_about(it: &Item, d: &Detail, q: &str) -> String {
    let q = if q.trim().is_empty() {
        "Take a look at this."
    } else {
        q.trim()
    };
    let p = format!("{q}\n\n{}", d.ctx);
    match &d.dir {
        Some(dir) => format!("C:{}\t{p}", dir.display()),
        None if it.kind == Kind::Agent => it.id.clone(),
        None => format!("c:{p}"),
    }
}

// ---- previews ----

/// What the palette shows beside the list for one item, and what it can do.
/// Plain data: drawn by the palette, sent to the companion app as JSON.
#[derive(Default)]
pub struct Detail {
    /// What Enter does, in a word.
    pub verb: &'static str,
    /// Alt+Enter: what it does, and the id that does it.
    pub alt: Option<(&'static str, String)>,
    /// Label and value rows (SIZE 12 KB).
    pub facts: Vec<(&'static str, String)>,
    /// Text shown as is: a file's first lines, a folder's entries, a clip.
    pub body: Vec<String>,
    /// One big line: a sum's result.
    pub big: String,
    /// Colour swatches: a theme.
    pub swatch: Vec<u32>,
    /// The windows of a workspace, in its screen's 0..1 space; true is this one.
    pub map: Vec<([f32; 4], bool)>,
    /// Keycaps: a keybind.
    pub keys: Vec<String>,
    /// A picture to show (PNG or JPEG), decoded by whoever draws it.
    pub image: Option<PathBuf>,
    /// What it is, for a question to your agent, and the folder to ask in.
    pub ctx: String,
    pub dir: Option<PathBuf>,
}

/// Lines `t` holds, at most `n`, tabs as spaces, none longer than 200 chars.
fn lines(t: &str, n: usize) -> Vec<String> {
    t.lines()
        .take(n)
        .map(|l| l.replace('\t', "    ").chars().take(200).collect())
        .collect()
}

/// The size of a PNG or JPEG from its first bytes.
fn dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(b"\x89PNG") && b.len() >= 24 {
        let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        return Some((n(16), n(20)));
    }
    // JPEG: walk the segments to the first start-of-frame.
    let mut i = 2;
    while i + 9 < b.len() && b[i] == 0xff {
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if matches!(b[i + 1], 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let n = |j: usize| u16::from_be_bytes([b[j], b[j + 1]]) as u32;
            return Some((n(i + 7), n(i + 5)));
        }
        i += 2 + len;
    }
    None
}

/// The preview of `it`. Reads a little (a file's head, a folder, a window's
/// workspace over IPC), so build it when the selection settles, not per key.
pub fn detail(it: &Item, used: &History) -> Detail {
    let (k, v) = it.id.split_at(2.min(it.id.len()));
    let mut d = Detail {
        verb: "Open",
        ctx: format!("{}: {}", it.kind.name(), it.title),
        ..Detail::default()
    };
    let ran = |d: &mut Detail| {
        if let Some(u) = used.get(&it.id) {
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(u.last);
            d.facts.push(("Runs", u.n.to_string()));
            if u.last > 0 {
                d.facts.push(("Last", ago(at)));
            }
        }
    };
    match (it.kind, k) {
        (Kind::App, _) => {
            d.verb = "Launch";
            d.body = vec![it.sub.clone()];
            d.facts.push(("Command", v.into()));
            if k == "t:" {
                d.facts.push(("In", "a terminal".into()));
            }
            ran(&mut d);
            d.ctx = format!("the app {} (runs `{v}`)", it.title);
        }
        (Kind::Window, _) => {
            d.verb = "Focus";
            d.alt = Some(("Close", format!("x:{v}")));
            window(&mut d, v);
            d.ctx = format!("the window \"{}\" ({})", it.title, it.extra);
        }
        (Kind::File, _) => file_detail(&mut d, Path::new(v)),
        (Kind::Clip, _) => {
            d.verb = "Copy";
            d.alt = Some(("Forget", format!("P:{v}")));
            let h = aosclip::History::default();
            let b = h.head(v, 16 << 10).unwrap_or_default();
            d.facts.push(("Copied", it.sub.clone()));
            match aosclip::mime(&b) {
                Some(m) if m.starts_with("image/") => {
                    let p = h.0.join(v);
                    if let Some((w, hh)) = dims(&b) {
                        d.facts.push(("Size", format!("{w} × {hh}")));
                    }
                    d.ctx = format!("this image from my clipboard: {}", p.display());
                    d.image = Some(p);
                }
                Some(_) => d.body = vec!["Binary data".into()],
                None => {
                    let t = String::from_utf8_lossy(&b);
                    d.body = lines(&t, 18);
                    let t: String = t.chars().take(4000).collect();
                    d.ctx = format!("this text from my clipboard:\n\n```\n{t}\n```");
                }
            }
        }
        (Kind::Key, _) => {
            d.verb = "Press";
            d.keys = it.hint.split(" + ").map(str::to_owned).collect();
        }
        (Kind::Calc, _) => {
            d.verb = "Copy";
            if let Some(c) = crate::calc::eval(&it.sub) {
                d.big = c.value;
                d.facts = c.table.into_iter().map(|(x, u)| (u, x)).collect();
            }
            d.ctx = format!("{} = {}", it.sub, v);
        }
        (Kind::Agent, _) => {
            d.verb = "Ask";
            d.body = lines(&it.sub, 18);
            d.ctx.clear();
        }
        (Kind::Setting, "m:") => {
            d.verb = "Settings";
            d.facts.push(("Module", v.into()));
            d.facts.push(("State", it.hint.clone()));
            d.body = vec![it.sub.clone()];
            d.ctx = format!("the Agent OS module {v} ({})", it.sub);
        }
        (Kind::Setting, "s:") => {
            d.verb = "Changes";
            d.facts.push(("Taken", it.sub.clone()));
            d.body = vec![
                "Boot it from the Snapshots menu at startup to get the".into(),
                "system back as it was. Enter lists what changed since.".into(),
            ];
        }
        (Kind::Setting, _) => {
            d.verb = "Apply";
            d.body = vec![it.sub.clone()];
            if let Some(n) = it.id.rsplit_once("theme ").map(|t| t.1) {
                d.swatch = swatch(&repo().join("themes").join(n).join("colors.toml"));
            }
            ran(&mut d);
        }
    }
    d
}

/// A theme's colours, in the order they read best side by side.
fn swatch(f: &Path) -> Vec<u32> {
    let t = fs::read_to_string(f).unwrap_or_default();
    [
        "background",
        "lighter_background",
        "dark_foreground",
        "foreground",
        "bright_foreground",
        "accent_deep",
        "accent",
        "cyan",
        "green",
        "yellow",
        "red",
        "magenta",
    ]
    .iter()
    .filter_map(|k| {
        let l = t
            .lines()
            .find(|l| l.split('=').next().is_some_and(|x| x.trim() == *k))?;
        u32::from_str_radix(
            l.split('=')
                .nth(1)?
                .trim()
                .trim_matches('"')
                .trim_start_matches('#'),
            16,
        )
        .ok()
    })
    .collect()
}

fn file_detail(d: &mut Detail, p: &Path) {
    let Ok(m) = fs::metadata(p) else {
        d.body = vec!["It is gone.".into()];
        return;
    };
    d.alt = Some(("Folder", format!("o:{}", p.display())));
    if let Ok(t) = m.modified() {
        d.facts.push(("Modified", ago(t)));
    }
    d.ctx = format!("the file {}", p.display());
    d.dir = Some(p.parent().unwrap_or(p).into());
    if m.is_dir() {
        d.ctx = format!("the folder {}", p.display());
        d.dir = Some(p.into());
        let mut v: Vec<(bool, String)> = fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (!e.path().is_dir(), n)
            })
            .filter(|e| !e.1.starts_with('.'))
            .collect();
        v.sort();
        d.facts.insert(0, ("Items", v.len().to_string()));
        d.body = v
            .into_iter()
            .take(18)
            .map(|(f, n)| if f { n } else { n + "/" })
            .collect();
        return;
    }
    d.facts.insert(0, ("Size", size(m.len())));
    let mut head = vec![0; 8192];
    let n = fs::File::open(p)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    head.truncate(n);
    if let Some((w, h)) = dims(&head) {
        d.facts.insert(0, ("Image", format!("{w} × {h}")));
        d.image = Some(p.into());
    } else if aosclip::mime(&head).is_none() {
        d.body = lines(&String::from_utf8_lossy(&head), 18);
    }
}

/// A window's facts, and its workspace as a map.
fn window(d: &mut Detail, addr: &str) {
    let all = clients();
    let Some(w) = all.iter().find(|w| w["address"] == addr) else {
        return;
    };
    let ws = &w["workspace"]["id"];
    let n = |v: &serde_json::Value, i: usize| v[i].as_f64().unwrap_or(0.0) as f32;
    d.facts
        .push(("App", w["class"].as_str().unwrap_or_default().into()));
    d.facts.push((
        "Workspace",
        w["workspace"]["name"].as_str().unwrap_or_default().into(),
    ));
    d.facts.push((
        "Size",
        format!("{} × {}", n(&w["size"], 0), n(&w["size"], 1)),
    ));
    if let Some(pid) = w["pid"].as_i64() {
        let st = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        if let Some(kb) = st
            .lines()
            .find_map(|l| l.strip_prefix("VmRSS:"))
            .and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok())
        {
            d.facts.push(("Memory", size(kb * 1024)));
        }
        d.facts.push(("PID", pid.to_string()));
    }
    // Its screen, in layout pixels.
    let mons: Vec<serde_json::Value> =
        serde_json::from_str(&hypr("j/monitors").unwrap_or_default()).unwrap_or_default();
    let Some(m) = mons.iter().find(|m| m["id"] == w["monitor"]) else {
        return;
    };
    let s = m["scale"].as_f64().unwrap_or(1.0).max(0.1) as f32;
    let f = |k: &str| m[k].as_f64().unwrap_or(0.0) as f32;
    let (mx, my, mw, mh) = (f("x"), f("y"), f("width") / s, f("height") / s);
    if mw < 1.0 || mh < 1.0 {
        return;
    }
    d.map = all
        .iter()
        .filter(|o| o["workspace"]["id"] == *ws && o["class"] != "aospal")
        .map(|o| {
            let (a, z) = (&o["at"], &o["size"]);
            (
                [
                    (n(a, 0) - mx) / mw,
                    (n(a, 1) - my) / mh,
                    n(z, 0) / mw,
                    n(z, 1) / mh,
                ],
                o["address"] == addr,
            )
        })
        .collect();
}

// ---- JSON for the companion app ----

/// A JSON string.
pub fn js(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// The list as JSON lines: `{"k":"App","t":..,"s":..,"h":..,"id":..}`.
pub fn json(items: &[Item]) -> String {
    items
        .iter()
        .map(|i| {
            format!(
                "{{\"k\":{},\"t\":{},\"s\":{},\"h\":{},\"id\":{}}}\n",
                js(i.kind.name()),
                js(&i.title),
                js(&i.sub),
                js(&i.hint),
                js(&i.id)
            )
        })
        .collect()
}

/// A preview as JSON, with the ids its actions run (`ask` takes the question
/// in place of `{q}`).
pub fn detail_json(it: &Item, d: &Detail) -> String {
    use serde_json::json;
    json!({
        "verb": d.verb,
        "alt": d.alt.as_ref().map(|a| [a.0, a.1.as_str()]),
        "facts": d.facts.iter().map(|f| [f.0, f.1.as_str()]).collect::<Vec<_>>(),
        "body": d.body,
        "big": d.big,
        "swatch": d.swatch.iter().map(|c| format!("#{c:06x}")).collect::<Vec<_>>(),
        "map": d.map.iter().map(|m| [m.0[0], m.0[1], m.0[2], m.0[3], f32::from(m.1)]).collect::<Vec<_>>(),
        "keys": d.keys,
        "image": d.image.is_some(),
        "ask": (it.kind != Kind::Agent).then(|| ask_about(it, d, "{q}")),
    })
    .to_string()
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
        let mk = |t: &str| {
            item(
                Kind::App,
                t.into(),
                String::new(),
                String::new(),
                format!("a:{t}"),
            )
        };
        let items = [
            mk("Task Manager"),
            mk("Kitty"),
            mk("Brave"),
            mk("Bluetooth"),
        ];
        let h = History::default();
        let r: Vec<String> = search(&items, "b", None, &h)
            .into_iter()
            .map(|i| i.title)
            .collect();
        assert_eq!(r, ["Brave", "Bluetooth"]);
        assert_eq!(search(&items, "man", None, &h)[0].title, "Task Manager");
        assert_eq!(search(&items, "tmg", None, &h)[0].title, "Task Manager");
        assert!(search(&items, "zz", None, &h).is_empty());
        // Word starts beat letters in the middle; the matched letters are marked.
        assert_eq!(search(&items, "tm", None, &h)[0].title, "Task Manager");
        assert_eq!(fuzzy("tm", "Task Manager").unwrap().1, 1 | 1 << 5);
        assert_eq!(fuzzy("man", "Task Manager").unwrap().1, 0b111 << 5);
    }

    #[test]
    fn learns() {
        let e = |n, qs: &str, id: &str| Use {
            n,
            last: now(),
            qs: qs.into(),
            id: id.into(),
        };
        let items = [
            item(
                Kind::App,
                "Terminal".into(),
                String::new(),
                String::new(),
                "a:term".into(),
            ),
            item(
                Kind::App,
                "Text Editor".into(),
                String::new(),
                String::new(),
                "a:edit".into(),
            ),
        ];
        let h = History::default();
        assert_eq!(search(&items, "te", None, &h)[0].id, "a:term");
        // Picked "Text Editor" from "te" before: it leads for "te" and "t".
        let h = History(vec![e(1, "te", "a:edit")]);
        assert_eq!(search(&items, "te", None, &h)[0].id, "a:edit");
        assert_eq!(search(&items, "t", None, &h)[0].id, "a:edit");
    }

    #[test]
    fn image_size() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x0d\x70\0\0\x05\xa0rest";
        assert_eq!(dims(png), Some((3440, 1440)));
        assert_eq!(tag("<a><num>7</num></a>", "num"), Some("7"));
    }

    #[test]
    fn strings() {
        assert_eq!(lua_str("x]]y"), "[=[x]]y]=]");
        assert_eq!(sh("it's"), r"'it'\''s'");
        assert_eq!(percent("a%20b"), "a b");
    }
}
