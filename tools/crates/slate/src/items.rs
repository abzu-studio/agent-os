//! What the desktop holds: the entries of the Desktop folder (files, folders and app
//! shortcuts, which are `.desktop` files), the grid cell each one sits in, and what
//! opening, dropping, renaming or trashing one does. The folder is the source of truth:
//! anything put there (by a file manager, a download, a script) shows on the desktop.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Dir,
    /// A `.desktop` shortcut: an app, or a link to a web page.
    App,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The file name in the Desktop folder.
    pub name: String,
    /// What the desktop shows: the shortcut's own name, else the file name.
    pub label: String,
    pub kind: Kind,
    pub glyph: char,
    /// Column and row on the grid.
    pub cell: (u16, u16),
    /// Last change, Unix seconds (for sorting by date).
    pub time: u64,
}

pub fn home() -> PathBuf {
    dial::home()
}

/// The Desktop folder: `XDG_DESKTOP_DIR` from `~/.config/user-dirs.dirs`, else `~/Desktop`.
pub fn dir() -> PathBuf {
    let h = home();
    fs::read_to_string(h.join(".config/user-dirs.dirs"))
        .ok()
        .and_then(|s| {
            let v = s
                .lines()
                .find_map(|l| l.trim().strip_prefix("XDG_DESKTOP_DIR="))?
                .trim_matches('"');
            let p = v.replacen("$HOME", &h.to_string_lossy(), 1);
            (p.starts_with('/') && p != h.to_string_lossy()).then(|| PathBuf::from(p))
        })
        .unwrap_or_else(|| h.join("Desktop"))
}

/// Slate's own files: the layout and the free workspaces.
pub fn cfg() -> PathBuf {
    home().join(".config/slate")
}

/// Every visible entry of the folder (hidden files stay hidden), in name order.
pub fn scan(dir: &Path) -> Vec<Item> {
    let mut v: Vec<Item> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if name.starts_with('.') {
                return None;
            }
            let p = e.path();
            let md = fs::metadata(&p).ok();
            let time = md
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let (kind, label, glyph) = if md.as_ref().is_some_and(|m| m.is_dir()) {
                (Kind::Dir, name.clone(), FOLDER)
            } else if let Some(e) = name
                .ends_with(".desktop")
                .then(|| Entry::read(&p))
                .flatten()
            {
                (Kind::App, e.name.clone(), e.glyph())
            } else {
                (Kind::File, name.clone(), file_glyph(&name))
            };
            Some(Item {
                name,
                label,
                kind,
                glyph,
                cell: (u16::MAX, u16::MAX),
                time,
            })
        })
        .collect();
    v.sort_by_key(|i| i.label.to_lowercase());
    v
}

pub const FOLDER: char = '\u{f024b}';

/// A glyph of the kit's typeface (JetBrains Mono Nerd Font, Material Design set) for a file.
pub fn file_glyph(name: &str) -> char {
    let ext = name
        .rsplit_once('.')
        .map_or("", |e| e.1)
        .to_ascii_lowercase();
    let c = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "svg" | "bmp" | "tif"
        | "tiff" | "raw" | "kra" | "xcf" => 0xf021f,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" => 0xf022b,
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" => 0xf0223,
        "pdf" => 0xf0226,
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" => 0xf05c4,
        "doc" | "docx" | "odt" | "rtf" => 0xf022c,
        "xls" | "xlsx" | "ods" | "csv" => 0xf021b,
        "ppt" | "pptx" | "odp" => 0xf0227,
        "rs" | "c" | "h" | "cpp" | "py" | "js" | "ts" | "go" | "java" | "lua" | "json" | "toml"
        | "yaml" | "yml" | "html" | "css" | "sql" => 0xf022e,
        "sh" | "bash" | "zsh" | "fish" => 0xf1183,
        "iso" | "img" => 0xf05ee,
        "txt" | "md" | "log" | "conf" | "ini" => 0xf0219,
        _ => 0xf0214,
    };
    char::from_u32(c).unwrap_or('?')
}

/// The parts of a `.desktop` file a desktop needs.
#[derive(Default, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub icon: String,
    pub exec: String,
    /// `Type=Link`: a web page or another file.
    pub url: String,
    pub terminal: bool,
}

impl Entry {
    pub fn read(p: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(p).ok()?)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut e = Entry::default();
        let mut on = false;
        for l in text.lines().map(str::trim) {
            if l.starts_with('[') {
                on = l == "[Desktop Entry]";
                continue;
            }
            let Some((k, v)) = l.split_once('=').filter(|_| on) else {
                continue;
            };
            let v = v.trim().to_owned();
            match k.trim() {
                "Name" => e.name = v,
                "Icon" => e.icon = v,
                "Exec" => e.exec = v,
                "URL" => e.url = v,
                "Terminal" => e.terminal = v == "true",
                _ => {}
            }
        }
        (!e.name.is_empty() && !(e.exec.is_empty() && e.url.is_empty())).then_some(e)
    }

    /// A glyph for the app from its icon name and command (lower case, any of the
    /// words), else a generic app or link.
    pub fn glyph(&self) -> char {
        let key = format!("{} {} {}", self.icon, self.exec, self.name).to_lowercase();
        let c = APPS
            .iter()
            .find(|(w, _)| w.split('|').any(|w| key.contains(w)))
            .map_or(
                if self.url.is_empty() {
                    0xf08c6
                } else {
                    0xf0337
                },
                |a| a.1,
            );
        char::from_u32(c).unwrap_or('?')
    }

    /// The command line for opening `files` with it: the Exec field codes filled in
    /// (`%f %u` the first, `%F %U` all, the rest dropped), each word shell-quoted.
    pub fn command(&self, files: &[PathBuf]) -> String {
        if !self.url.is_empty() {
            return format!("xdg-open {}", dial::sh(&self.url));
        }
        let q = |p: &PathBuf| dial::sh(&p.to_string_lossy());
        let mut out = Vec::new();
        for w in words(&self.exec) {
            match w.as_str() {
                "%f" | "%u" => out.extend(files.first().map(q)),
                "%F" | "%U" => out.extend(files.iter().map(q)),
                w if w.len() == 2 && w.starts_with('%') => {}
                w => out.push(dial::sh(&w.replace("%%", "%"))),
            }
        }
        let cmd = out.join(" ");
        if self.terminal {
            format!("kitty -e {cmd}")
        } else {
            cmd
        }
    }
}

/// An Exec value's words: spaces split, double quotes group, backslash escapes.
fn words(s: &str) -> Vec<String> {
    let (mut v, mut w, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' => w.extend(it.next()),
            c if c.is_whitespace() && !quoted => {
                if any || !w.is_empty() {
                    v.push(std::mem::take(&mut w));
                }
                any = false;
            }
            c => w.push(c),
        }
    }
    if any || !w.is_empty() {
        v.push(w);
    }
    v
}

/// Well-known apps' glyphs, by a word of their icon name or command.
const APPS: &[(&str, u32)] = &[
    ("firefox", 0xf0239),
    ("chrom", 0xf02af),
    ("brave", 0xf059f),
    ("steam", 0xf04d3),
    ("discord|vesktop", 0xf066f),
    ("spotify", 0xf04c7),
    ("code|codium", 0xf0a1e),
    (
        "kitty|terminal|alacritty|foot|konsole|wezterm|ghostty",
        0xf018d,
    ),
    ("dolphin|nautilus|thunar|nemo|files", 0xf024b),
    ("thunderbird|mail", 0xf01ee),
    ("vlc|mpv|celluloid", 0xf057c),
    ("gimp|krita|inkscape", 0xf021f),
    ("blender", 0xf0ceb),
    ("libreoffice", 0xf0219),
    ("obsidian|notes", 0xf039a),
    ("slack", 0xf04b1),
    ("telegram|signal|whatsapp", 0xf0369),
    ("lutris|heroic|epic|game", 0xf0296),
    ("1password|keepass|bitwarden", 0xf033e),
    ("calc", 0xf00ec),
    ("claude|codex|gemini", 0xf06a9),
    ("settings|dial", 0xf0493),
];

/// The grid's size in cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
}

/// Where each item sat, by file name: `~/.config/slate/layout`, `col row name` lines.
pub struct Layout {
    pub at: HashMap<String, (u16, u16)>,
    file: PathBuf,
}

impl Layout {
    pub fn load() -> Self {
        let file = cfg().join("layout");
        let at = fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, ' ');
                let c = p.next()?.parse().ok()?;
                let r = p.next()?.parse().ok()?;
                Some((p.next()?.to_owned(), (c, r)))
            })
            .collect();
        Layout { at, file }
    }

    /// Remember where `items` are now, and the cells kept for names in `also` (on
    /// their way); written only when something changed.
    pub fn keep(&mut self, items: &[Item], also: &[(String, (u16, u16))]) {
        let mut changed = false;
        for i in items {
            changed |= self.at.insert(i.name.clone(), i.cell) != Some(i.cell);
        }
        // Gone from the folder: forgotten.
        let before = self.at.len();
        self.at
            .retain(|n, _| items.iter().any(|i| &i.name == n) || also.iter().any(|a| &a.0 == n));
        if !changed && before == self.at.len() {
            return;
        }
        let mut lines: Vec<String> = self
            .at
            .iter()
            .map(|(n, (c, r))| format!("{c} {r} {n}"))
            .collect();
        lines.sort();
        let _ = fs::create_dir_all(cfg());
        let tmp = self.file.with_extension("new");
        if fs::write(&tmp, lines.join("\n") + "\n").is_ok() {
            let _ = fs::rename(tmp, &self.file);
        }
    }
}

/// Put every item in a cell: its remembered one if that is on the grid and free,
/// else the first free cell, top to bottom then left to right (as Windows does). An
/// item that finds no cell goes past the last column, off screen until there is room.
pub fn place(items: &mut [Item], at: &HashMap<String, (u16, u16)>, g: Grid) {
    let mut taken = std::collections::HashSet::new();
    for i in items.iter_mut() {
        i.cell = match at.get(&i.name) {
            Some(&c) if c.0 < g.cols && c.1 < g.rows && taken.insert(c) => c,
            _ => (u16::MAX, u16::MAX),
        };
    }
    let mut next = (0u16, 0u16);
    for i in items.iter_mut().filter(|i| i.cell.0 == u16::MAX) {
        while taken.contains(&next) {
            next = if next.1 + 1 < g.rows.max(1) {
                (next.0, next.1 + 1)
            } else {
                (next.0 + 1, 0)
            };
        }
        i.cell = next;
        taken.insert(next);
    }
}

/// The free cell nearest `want` (by distance on the grid), skipping `taken`.
pub fn nearest(want: (u16, u16), taken: &[(u16, u16)], g: Grid) -> (u16, u16) {
    let mut best = (u32::MAX, want);
    for c in 0..g.cols {
        for r in 0..g.rows {
            if taken.contains(&(c, r)) {
                continue;
            }
            let d =
                (c as i32 - want.0 as i32).pow(2) as u32 + (r as i32 - want.1 as i32).pow(2) as u32;
            if d < best.0 {
                best = (d, (c, r));
            }
        }
    }
    best.1
}

/// Open an item: a shortcut runs its app (with `files`, when some are dropped on it),
/// anything else opens in its default app. Through Hyprland, so it outlives us.
pub fn open(dir: &Path, it: &Item, files: &[PathBuf]) {
    let p = dir.join(&it.name);
    let cmd = match it.kind {
        Kind::App => match Entry::read(&p) {
            Some(e) => e.command(files),
            None => return,
        },
        _ => format!("xdg-open {}", dial::sh(&p.to_string_lossy())),
    };
    if dial::exec(&cmd).is_err() {
        let _ = Command::new("setsid")
            .args(["-f", "sh", "-c", &cmd])
            .stdin(Stdio::null())
            .status();
    }
}

/// A name for `name` in `dir` that nothing uses yet: `name`, `name 2`, `name 3`...
/// (before the extension).
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|n| match n {
            1 => dir.join(name),
            n => dir.join(format!("{stem} {n}{ext}")),
        })
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| dir.join(name))
}

/// File copies and moves in flight: `cp` and `mv` run on their own, so a large copy
/// never holds the desktop up; the folder's watch shows each file as it lands.
#[derive(Default)]
pub struct Jobs(Vec<Child>);

impl Jobs {
    /// Any still running?
    pub fn busy(&mut self) -> bool {
        self.0.retain_mut(|c| c.try_wait().ok().flatten().is_none());
        !self.0.is_empty()
    }

    /// Bring `paths` into `dest`: moved, or copied, each under a free name (returned).
    /// A path already in `dest`, or `dest` itself, stays where it is.
    pub fn bring(&mut self, paths: &[PathBuf], dest: &Path, mv: bool) -> Vec<String> {
        self.busy();
        let mut names = Vec::new();
        for p in paths {
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if p.parent() == Some(dest) || dest.starts_with(p) {
                continue;
            }
            let to = free_name(dest, name);
            names.extend(to.file_name().map(|n| n.to_string_lossy().into_owned()));
            let mut c = Command::new(if mv { "mv" } else { "cp" });
            if !mv {
                c.arg("-a");
            }
            if let Ok(ch) = c.args(["-n", "--"]).arg(p).arg(&to).spawn() {
                self.0.push(ch);
            }
        }
        names
    }
}

/// Into the trash (the freedesktop trash every file manager shows), never deleted.
pub fn trash(dir: &Path, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let _ = Command::new("gio")
        .arg("trash")
        .arg("--")
        .args(names.iter().map(|n| dir.join(n)))
        .stdin(Stdio::null())
        .spawn()
        .and_then(|mut c| c.wait());
}

/// A new folder ("New folder", "New folder 2"...); its name.
pub fn new_folder(dir: &Path) -> Option<String> {
    let p = free_name(dir, "New folder");
    fs::create_dir(&p).ok()?;
    Some(p.file_name()?.to_string_lossy().into_owned())
}

/// Rename `from` to `to` in `dir`, never over another file. A shortcut keeps its file
/// name and changes the name it shows.
pub fn rename(dir: &Path, it: &Item, to: &str) -> bool {
    let to = to.trim();
    if to.is_empty() || to.contains('/') || to == it.label {
        return false;
    }
    let p = dir.join(&it.name);
    if it.kind == Kind::App {
        let Ok(t) = fs::read_to_string(&p) else {
            return false;
        };
        let mut on = false;
        let out: Vec<String> = t
            .lines()
            .map(|l| {
                if l.starts_with('[') {
                    on = l.trim() == "[Desktop Entry]";
                }
                if on && l.trim_start().starts_with("Name=") {
                    format!("Name={to}")
                } else {
                    l.to_owned()
                }
            })
            .collect();
        return fs::write(&p, out.join("\n") + "\n").is_ok();
    }
    let q = dir.join(to);
    fs::symlink_metadata(&q).is_err() && fs::rename(p, q).is_ok()
}

/// A link to a web page dropped on the desktop: a shortcut that opens it; its name.
pub fn link(dir: &Path, url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url);
    let host = host
        .split('/')
        .next()
        .unwrap_or(host)
        .trim_start_matches("www.");
    let name: String = host
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let p = free_name(dir, &format!("{name}.desktop"));
    let _ = fs::write(
        &p,
        format!("[Desktop Entry]\nType=Link\nName={host}\nIcon=text-html\nURL={url}\n"),
    );
    p.file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

/// `text/uri-list` for `paths`.
pub fn uri_list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| {
            let mut s = String::from("file://");
            for b in p.to_string_lossy().bytes() {
                if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                    s.push(b as char);
                } else {
                    s.push_str(&format!("%{b:02X}"));
                }
            }
            s + "\r\n"
        })
        .collect()
}

/// The files and web links in a `text/uri-list`.
pub fn parse_uris(s: &str) -> (Vec<PathBuf>, Vec<String>) {
    let (mut files, mut links) = (Vec::new(), Vec::new());
    for l in s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if let Some(p) = l.strip_prefix("file://") {
            // file://host/path: the path starts at the first slash.
            let p = &p[p.find('/').unwrap_or(0)..];
            files.push(PathBuf::from(std::ffi::OsString::from(
                String::from_utf8_lossy(&unescape(p)).into_owned(),
            )));
        } else if l.starts_with("http://") || l.starts_with("https://") {
            links.push(l.to_owned());
        }
    }
    (files, links)
}

fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (
            b[i],
            b.get(i + 1).and_then(|&c| hex(c)),
            b.get(i + 2).and_then(|&c| hex(c)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_command() {
        let e = Entry::parse(
            "[Desktop Entry]\nName=Files\nExec=dolphin --new-window %U\nIcon=system-file-manager\n[Desktop Action x]\nName=Other\n",
        )
        .unwrap();
        assert_eq!(e.name, "Files");
        assert_eq!(e.glyph(), FOLDER);
        assert_eq!(
            e.command(&["/a b".into(), "/c".into()]),
            "'dolphin' '--new-window' '/a b' '/c'"
        );
        assert_eq!(e.command(&[]), "'dolphin' '--new-window'");
        let q = Entry::parse("[Desktop Entry]\nName=Q\nExec=\"/opt/my app/run\" -x %f\n").unwrap();
        assert_eq!(q.command(&["/f".into()]), "'/opt/my app/run' '-x' '/f'");
        assert!(Entry::parse("[Desktop Entry]\nName=X\n").is_none());
    }

    #[test]
    fn placing() {
        let it = |n: &str| Item {
            name: n.into(),
            label: n.into(),
            kind: Kind::File,
            glyph: 'x',
            cell: (0, 0),
            time: 0,
        };
        let mut v = vec![it("a"), it("b"), it("c"), it("d")];
        let mut at = HashMap::new();
        at.insert("c".to_owned(), (0, 0));
        at.insert("d".to_owned(), (9, 9));
        place(&mut v, &at, Grid { cols: 3, rows: 2 });
        let cells: Vec<_> = v.iter().map(|i| i.cell).collect();
        assert_eq!(cells, [(0, 1), (1, 0), (0, 0), (1, 1)]);
        assert_eq!(
            nearest((0, 0), &[(0, 0), (0, 1)], Grid { cols: 3, rows: 2 }),
            (1, 0)
        );
    }

    #[test]
    fn uris() {
        let l = uri_list(&["/home/u/My File#1.txt".into()]);
        assert_eq!(l, "file:///home/u/My%20File%231.txt\r\n");
        let (f, w) = parse_uris(&(l + "# c\nhttps://example.org/x\nfile://host/tmp/a\n"));
        assert_eq!(f, [PathBuf::from("/home/u/My File#1.txt"), "/tmp/a".into()]);
        assert_eq!(w, ["https://example.org/x"]);
    }

    #[test]
    fn names() {
        let d = std::env::temp_dir().join(format!("slate-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "").unwrap();
        assert_eq!(free_name(&d, "a.txt"), d.join("a 2.txt"));
        assert_eq!(free_name(&d, "b"), d.join("b"));
        fs::remove_dir_all(&d).unwrap();
    }
}
