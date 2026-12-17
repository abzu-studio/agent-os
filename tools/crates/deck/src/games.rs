//! The games tab (module "gaming"): the Steam games installed on the desktop.
//!
//! To the page: `{"steam":running,"game":name|null,"console":screen|null,"apps":[[id,name,bytes,played],..]}`,
//! the games of every Steam library, last played first (`played`: Unix seconds, 0 never),
//! from Steam's own files (libraryfolders.vdf, appmanifest_<id>.acf: no Steam API, no
//! network). Whether Steam runs, from its pid file; the game auto game mode holds, from
//! scripts/gamemode's state file; the console screen (dotfiles/hypr/gaming.lua, where Big
//! Picture and every game open), from Hyprland's `console` workspace. Sent on open and when any of it changes (the library is
//! read every 10 s, the rest every second). From the page: `[0]` open Steam, `[1]` Big
//! Picture, `[2, digits..]` play that app id. Hyprland runs each, so Steam is not ours.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Games {
    home: PathBuf,
    last: Vec<u8>,
    apps: String,
    console: Option<String>,
    read: Instant,
    at: Instant,
}

pub fn open() -> std::io::Result<Box<dyn crate::Module>> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let now = Instant::now();
    Ok(Box::new(Games {
        apps: apps(&home),
        console: console(),
        home,
        last: Vec::new(),
        read: now,
        at: now,
    }))
}

/// A Valve key-value line's key and value: `"name"  "Portal 2"`.
fn kv(l: &str) -> Option<(&str, &str)> {
    let mut p = l.split('"');
    Some((p.nth(1)?, p.nth(1)?))
}

/// Steam's own tools (Proton, the runtimes, the shared redistributables), not games.
fn tool(name: &str) -> bool {
    ["Proton", "Steam Linux Runtime", "Steamworks Common"]
        .iter()
        .any(|t| name.starts_with(t))
}

/// Every installed game as JSON rows, last played first.
fn apps(home: &Path) -> String {
    let steam = home.join(".local/share/Steam");
    let lf = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut libs: Vec<PathBuf> = lf
        .lines()
        .filter_map(kv)
        .filter(|(k, _)| *k == "path")
        .map(|(_, v)| PathBuf::from(v.replace("\\\\", "\\")))
        .collect();
    if libs.is_empty() {
        libs.push(steam);
    }
    let mut rows: Vec<(u64, String)> = libs
        .iter()
        .filter_map(|l| fs::read_dir(l.join("steamapps")).ok())
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("appmanifest_"))
        .filter_map(|e| {
            let m = fs::read_to_string(e.path()).ok()?;
            let (mut id, mut name, mut size, mut played) = ("", "", "0", "0");
            for (k, v) in m.lines().filter_map(kv) {
                match k {
                    "appid" => id = v,
                    "name" => name = v,
                    "SizeOnDisk" => size = v,
                    "LastPlayed" => played = v,
                    _ => {}
                }
            }
            let (id, played) = (id.parse::<u64>().ok()?, played.parse().unwrap_or(0));
            (!name.is_empty() && !tool(name)).then(|| {
                let size: u64 = size.parse().unwrap_or(0);
                let row = format!("[{id},{},{size},{played}]", crate::js(name));
                (played, row)
            })
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let rows: Vec<String> = rows.into_iter().map(|r| r.1).collect();
    format!("[{}]", rows.join(","))
}

/// The console screen's monitor: the one holding Hyprland's `console` workspace, if a host
/// set one up (`console_screen` in dotfiles/hypr/gaming.lua).
fn console() -> Option<String> {
    monitor_of(&crate::desktop::hypr("j/workspaces").ok()?, "console")
}

/// In `hyprctl -j workspaces` output, the monitor of the workspace named `name`.
fn monitor_of(json: &str, name: &str) -> Option<String> {
    let at = json.find(&format!(r#""name": "{name}""#))?;
    let rest = &json[at..];
    let end = rest.find('}').unwrap_or(rest.len());
    let (_, v) = rest[..end].split_once(r#""monitor": ""#)?;
    Some(v.split('"').next()?.to_owned())
}

impl Games {
    /// Is Steam running? Its pid file names its main process.
    fn running(&self) -> bool {
        fs::read_to_string(self.home.join(".steam/steam.pid"))
            .ok()
            .and_then(|p| p.trim().parse::<u32>().ok())
            .is_some_and(|p| Path::new(&format!("/proc/{p}")).exists())
    }

    fn frame(&self) -> Vec<u8> {
        let game = fs::read_to_string(crate::runtime().join("agent-os-game"))
            .map_or("null".into(), |g| crate::js(g.trim()));
        format!(
            r#"{{"steam":{},"game":{game},"console":{},"apps":{}}}"#,
            self.running(),
            self.console.as_deref().map_or("null".into(), crate::js),
            self.apps
        )
        .into_bytes()
    }
}

impl crate::Module for Games {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.last = self.frame();
        vec![self.last.clone()]
    }

    fn msg(&mut self, m: &[u8]) {
        let url = match m {
            [0] => "steam://open/games".to_owned(),
            [1] => "steam://open/bigpicture".to_owned(),
            [2, id @ ..] if !id.is_empty() && id.iter().all(u8::is_ascii_digit) => {
                format!("steam://rungameid/{}", String::from_utf8_lossy(id))
            }
            _ => return,
        };
        // ~/.local/bin/steam (scripts/steam), started by Hyprland: it outlives deck.
        let _ = crate::desktop::hypr(&format!(
            r#"dispatch hl.dsp.exec_cmd("{}/.local/bin/steam {url}")"#,
            self.home.display()
        ));
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.at.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.at = Instant::now();
        if self.read.elapsed() >= Duration::from_secs(10) {
            self.read = self.at;
            self.apps = apps(&self.home);
            self.console = console();
        }
        let f = self.frame();
        if f != self.last {
            self.last = f;
            out.push(self.last.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_monitor() {
        let j = r#"[{"id": 1, "name": "1", "monitor": "DP-2"}, {"id": -98, "name": "console", "monitor": "HDMI-A-1", "windows": 1}]"#;
        assert_eq!(monitor_of(j, "console").as_deref(), Some("HDMI-A-1"));
        assert_eq!(monitor_of(j, "modules"), None);
    }

    #[test]
    fn library() {
        let h = std::env::temp_dir().join(format!("deck-games-{}", std::process::id()));
        let lib = h.join("games");
        fs::create_dir_all(h.join(".local/share/Steam/steamapps")).unwrap();
        fs::create_dir_all(lib.join("steamapps")).unwrap();
        fs::write(
            h.join(".local/share/Steam/steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                lib.display()
            ),
        )
        .unwrap();
        let acf = |id: u32, name: &str, played: u64| {
            fs::write(
                lib.join(format!("steamapps/appmanifest_{id}.acf")),
                format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"SizeOnDisk\"\t\t\"1000\"\n\t\"LastPlayed\"\t\t\"{played}\"\n}}\n"),
            )
            .unwrap();
        };
        acf(620, "Portal 2", 100);
        acf(1145360, "Hades", 200);
        acf(1493710, "Proton Experimental", 300);
        assert_eq!(
            apps(&h),
            r#"[[1145360,"Hades",1000,200],[620,"Portal 2",1000,100]]"#
        );
        fs::remove_dir_all(&h).unwrap();
    }
}
