//! The desktop tab: Hyprland's workspaces and focused window, over its IPC.
//!
//! To the page: `{"ws":[..],"on":{..},"win":{..},"light":bool,"game":name|null,
//! "bat":[percent,charging,plugged]|null}`, hyprctl's own JSON for workspaces,
//! the active workspace and the active window, whether the day theme is on,
//! the game auto game mode holds (scripts/gamemode) and a laptop's battery,
//! whenever Hyprland reports a change on its event socket, game mode starts
//! or ends, or the charge changes (read every 30 s, as the bar does a minute). From the page: `[0, n]` go to
//! workspace n (0: the modules workspace), `[1, n]` move the window there,
//! `[2]` fullscreen, `[3]` float, `[4]` close, `[5]` flip light/dark (as the bar's sun/moon does), `[6]` lock
//! the screen (as Super+L does; unlocking takes the password at the desktop).

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Instant;

use aosset::battery::{self, Battery};

struct Desktop {
    events: UnixStream,
    dirty: bool,
    game: Option<String>,
    /// The battery as last sent and when it was read; None on a desktop.
    bat: Option<(Battery, Instant)>,
}

/// The game auto game mode is on for, from its state file.
fn game() -> Option<String> {
    let g = std::fs::read_to_string(crate::runtime().join("aosgame")).ok()?;
    Some(g.trim().to_owned())
}

/// The running Hyprland's socket directory.
fn dir() -> io::Result<PathBuf> {
    let rt = crate::runtime().join("hypr");
    Ok(match std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(s) => rt.join(s),
        None => std::fs::read_dir(&rt)?
            .flatten()
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .ok_or(io::ErrorKind::NotFound)?
            .path(),
    })
}

/// One request on Hyprland's IPC socket, and its answer.
pub fn hypr(cmd: &str) -> io::Result<String> {
    let mut o = String::new();
    let mut s = UnixStream::connect(dir()?.join(".socket.sock"))?;
    s.write_all(cmd.as_bytes())?;
    s.read_to_string(&mut o)?;
    Ok(o)
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let events = UnixStream::connect(dir()?.join(".socket2.sock"))?;
    events.set_nonblocking(true)?;
    Ok(Box::new(Desktop {
        events,
        dirty: true,
        game: None,
        bat: battery::battery().map(|b| (b, Instant::now())),
    }))
}

impl Desktop {
    fn json(&self, what: &str) -> String {
        let j = hypr(&format!("j/{what}")).unwrap_or_default();
        if j.trim_start().starts_with(['{', '[']) {
            j
        } else {
            "null".into()
        }
    }
}

impl crate::Module for Desktop {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.dirty = false;
        self.game = game();
        let g = self.game.as_deref().map_or("null".into(), crate::js);
        let (ws, on, win) = (
            self.json("workspaces"),
            self.json("activeworkspace"),
            self.json("activewindow"),
        );
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let light = std::fs::read_to_string(home.join(".config/agent-os/theme/colors.toml"))
            .is_ok_and(|t| {
                t.lines()
                    .filter_map(|l| l.split_once('='))
                    .any(|(k, v)| k.trim() == "mode" && v.trim().trim_matches('"') == "light")
            });
        let bat = self.bat.map_or("null".into(), |(b, _)| {
            format!("[{},{},{}]", b.pct, b.charging, b.plugged)
        });
        vec![
            format!(
                r#"{{"ws":{ws},"on":{on},"win":{win},"light":{light},"game":{g},"bat":{bat}}}"#
            )
            .into_bytes(),
        ]
    }

    fn msg(&mut self, m: &[u8]) {
        let lua = match *m {
            [o @ (0 | 1), n @ 0..=10] => {
                let ws = if n == 0 {
                    "\"name:modules\"".into()
                } else {
                    n.to_string()
                };
                if o == 0 {
                    format!("hl.dsp.focus({{ workspace = {ws} }})")
                } else {
                    format!("hl.dsp.window.move({{ workspace = {ws} }})")
                }
            }
            [2] => r#"hl.dsp.window.fullscreen({ mode = "fullscreen", action = "toggle" })"#.into(),
            [3] => r#"hl.dsp.window.float({ action = "toggle" })"#.into(),
            [4] => "hl.dsp.window.close()".into(),
            // Run by Hyprland: daynight restarts aospad, so it must not be our child.
            [5] => {
                let home = std::env::var_os("HOME").unwrap_or_default();
                format!(
                    r#"hl.dsp.exec_cmd("{}/.config/agent-os/repo/scripts/daynight toggle")"#,
                    home.display()
                )
            }
            [6] => r#"hl.dsp.exec_cmd("pidof hyprlock || hyprlock")"#.into(),
            _ => return,
        };
        let _ = hypr(&format!("dispatch {lua}"));
        self.dirty = true;
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let mut b = [0; 4096];
        while let Ok(1..) = self.events.read(&mut b) {
            self.dirty = true;
        }
        if let Some((b, at)) = self.bat.as_mut()
            && at.elapsed().as_secs() >= 30
        {
            *at = Instant::now();
            let now = battery::battery().unwrap_or(*b);
            self.dirty |= now != *b;
            *b = now;
        }
        if self.dirty || game() != self.game {
            out.extend(self.hello());
        }
    }
}
