//! Hyprland IPC over its two Unix sockets: `.socket.sock` for requests and
//! `.socket2.sock` for the event stream. No polling: the bar sleeps until
//! Hyprland writes an event.
//!
//! Dispatch syntax changed with the Lua config (Hyprland 0.55+): the old
//! `dispatch workspace 3` becomes `dispatch hl.dsp.focus({ workspace = "3" })`.
//! The bar tries the Lua form first, falls back to the legacy form, and
//! remembers which one worked.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    /// Numbered workspaces, then the modules workspace (`name:modules`, the
    /// only named one shown) under its negative id.
    pub workspaces: Vec<i32>,
    pub active: i32,
    pub fullscreen: bool,
    /// Set when Hyprland reloads its config (the theme script does this).
    pub reloaded: bool,
}

pub struct Client {
    pub addr: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub class: String,
}

pub enum Dispatch {
    Workspace(i32),
    Fullscreen,
}

impl Dispatch {
    fn lua(&self) -> String {
        match self {
            Dispatch::Workspace(n) => {
                format!(
                    "dispatch hl.dsp.focus({{ workspace = \"{}\" }})",
                    target(*n)
                )
            }
            Dispatch::Fullscreen => {
                "dispatch hl.dsp.window.fullscreen({ mode = \"fullscreen\" })".into()
            }
        }
    }

    fn legacy(&self) -> String {
        match self {
            Dispatch::Workspace(n) => format!("dispatch workspace {}", target(*n)),
            Dispatch::Fullscreen => "dispatch fullscreen 0".into(),
        }
    }
}

pub struct Hypr {
    dir: PathBuf,
    pub events: Option<UnixStream>,
    buf: Vec<u8>,
    lua: Option<bool>,
}

impl Hypr {
    /// Returns None when not running under Hyprland.
    pub fn connect() -> Option<Self> {
        let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
        let mut dir = PathBuf::from(runtime).join("hypr").join(&sig);
        if !dir.exists() {
            dir = PathBuf::from("/tmp/hypr").join(&sig);
        }
        let events = UnixStream::connect(dir.join(".socket2.sock")).ok()?;
        events.set_nonblocking(true).ok()?;
        Some(Hypr {
            dir,
            events: Some(events),
            buf: Vec::with_capacity(4096),
            lua: None,
        })
    }

    fn request(&self, cmd: &str) -> io::Result<String> {
        let mut s = UnixStream::connect(self.dir.join(".socket.sock"))?;
        s.write_all(cmd.as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    }

    pub fn dispatch(&mut self, d: &Dispatch) {
        let ok = |r: io::Result<String>| r.is_ok_and(|s| s.trim() == "ok");
        match self.lua {
            Some(true) => drop(self.request(&d.lua())),
            Some(false) => drop(self.request(&d.legacy())),
            None => {
                if ok(self.request(&d.lua())) {
                    self.lua = Some(true);
                } else if ok(self.request(&d.legacy())) {
                    self.lua = Some(false);
                }
            }
        }
    }

    /// Full state query, used at startup.
    pub fn snapshot(&self) -> State {
        let mut st = State::default();
        if let Ok(out) = self.request("workspaces") {
            for id in out.lines().filter_map(workspace) {
                add(&mut st, id);
            }
        }
        if let Ok(out) = self.request("activeworkspace") {
            st.active = out.lines().find_map(workspace).unwrap_or(1);
        }
        st.fullscreen = self.active_fullscreen();
        st
    }

    fn active_fullscreen(&self) -> bool {
        self.request("activewindow").is_ok_and(|out| {
            out.lines()
                .find_map(|l| l.trim().strip_prefix("fullscreen: "))
                .is_some_and(|v| v.trim() != "0" && v.trim() != "false")
        })
    }

    /// Focused monitor in logical pixels: (x, y, w, h).
    pub fn monitor(&self) -> (f32, f32, f32, f32) {
        let out = self.request("monitors").unwrap_or_default();
        let mon = out
            .split("Monitor ")
            .find(|m| m.contains("focused: yes"))
            .unwrap_or("");
        let field = |k: &str| {
            mon.lines()
                .find_map(|l| l.trim().strip_prefix(k).map(str::trim))
        };
        let scale = field("scale: ")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0f32);
        // "\t3440x1440@165.00000 at 0x0"
        let geo = mon.lines().nth(1).unwrap_or("");
        let nums: Vec<f32> = geo
            .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
            .filter_map(|n| n.parse().ok())
            .collect();
        match nums[..] {
            [w, h, _, x, y, ..] => (x, y, w / scale, h / scale),
            _ => (0.0, 0.0, 1920.0, 1080.0),
        }
    }

    /// Visible windows on workspace `ws`: (address, x, y, w, h, class).
    pub fn clients(&self, ws: i32) -> Vec<Client> {
        let out = self.request("clients").unwrap_or_default();
        out.split("Window ")
            .filter_map(|b| {
                let addr = u64::from_str_radix(b.split_whitespace().next()?, 16).ok()?;
                let f = |k: &str| b.lines().find_map(|l| l.trim().strip_prefix(k));
                let pair = |k| -> Option<(f32, f32)> {
                    let (a, b) = f(k)?.split_once(',')?;
                    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
                };
                let on_ws = key(f("workspace: ")?.split_whitespace().next()?, "") == Some(ws);
                let shown = f("mapped: ") == Some("1") && f("hidden: ") != Some("1");
                let ((x, y), (w, h)) = (pair("at: ")?, pair("size: ")?);
                let class = f("class: ")?.into();
                (on_ws && shown).then_some(Client {
                    addr,
                    x,
                    y,
                    w,
                    h,
                    class,
                })
            })
            .collect()
    }

    /// Drain pending events into `st`. Returns (changed, still_connected).
    pub fn read_events(&mut self, st: &mut State) -> (bool, bool) {
        let Some(sock) = self.events.as_mut() else {
            return (false, false);
        };
        let mut chunk = [0u8; 4096];
        loop {
            match sock.read(&mut chunk) {
                Ok(0) => {
                    self.events = None;
                    return (false, false);
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.events = None;
                    return (false, false);
                }
            }
        }
        let mut changed = false;
        let mut requery = false;
        let end = self
            .buf
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |i| i + 1);
        for line in self.buf[..end].split(|&c| c == b'\n') {
            let Ok(line) = std::str::from_utf8(line) else {
                continue;
            };
            let Some((ev, data)) = line.split_once(">>") else {
                continue;
            };
            let (first, name) = data.split_once(',').unwrap_or((data, ""));
            let first_id = || key(first, name);
            match ev {
                "workspacev2" => {
                    if let Some(id) = first_id() {
                        changed |= set_active(st, id);
                        requery = true;
                    }
                }
                "focusedmonv2" => {
                    if let Some(id) = data.rsplit(',').next().and_then(|s| key(s, "")) {
                        changed |= set_active(st, id);
                        requery = true;
                    }
                }
                "createworkspacev2" => {
                    if let Some(id) = first_id() {
                        changed |= add(st, id);
                    }
                }
                "destroyworkspacev2" => {
                    if let Some(id) = first_id() {
                        let n = st.workspaces.len();
                        st.workspaces.retain(|&w| w != id);
                        changed |= st.workspaces.len() != n;
                    }
                }
                "fullscreen" => {
                    let fs = data.trim() == "1";
                    changed |= st.fullscreen != fs;
                    st.fullscreen = fs;
                }
                "activewindowv2" | "closewindow" => requery = true,
                "configreloaded" => {
                    st.reloaded = true;
                    changed = true;
                }
                _ => {}
            }
        }
        self.buf.drain(..end);
        if requery {
            let fs = self.active_fullscreen();
            changed |= st.fullscreen != fs;
            st.fullscreen = fs;
        }
        (changed, true)
    }
}

fn set_active(st: &mut State, id: i32) -> bool {
    add(st, id);
    let changed = st.active != id;
    st.active = id;
    changed
}

/// The id the bar keeps for the modules workspace, which Hyprland 0.57
/// names without a number (`workspace modules (modules)`, `workspacev2>>modules,modules`).
pub const MODULES: i32 = -1;

/// A workspace token (and its name, where the event has one) as an id.
fn key(tok: &str, name: &str) -> Option<i32> {
    if tok == "modules" || name == "modules" {
        Some(MODULES)
    } else {
        tok.parse().ok()
    }
}

/// Show a numbered workspace or the modules one; numbers first, in order.
fn add(st: &mut State, id: i32) -> bool {
    if !(id > 0 || id == MODULES) || st.workspaces.contains(&id) {
        return false;
    }
    st.workspaces.push(id);
    st.workspaces.sort_unstable_by_key(|&w| (w < 0, w));
    true
}

/// What `focus` takes for a shown workspace id.
fn target(n: i32) -> String {
    if n < 0 {
        "name:modules".into()
    } else {
        n.to_string()
    }
}

/// `workspace 3 (3) on monitor DP-1:` (0.57+) or `workspace ID 3 ...` -> 3
fn workspace(line: &str) -> Option<i32> {
    let rest = line.strip_prefix("workspace ")?;
    let rest = rest.strip_prefix("ID ").unwrap_or(rest);
    let (id, rest) = rest.split_once(' ')?;
    key(id, rest.strip_prefix('(')?.split_once(')')?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_workspace_lines() {
        assert_eq!(workspace("workspace ID 3 (3) on monitor DP-1:"), Some(3));
        assert_eq!(
            workspace("workspace ID -98 (special:x) on monitor DP-1:"),
            Some(-98)
        );
        assert_eq!(workspace("workspace 1 (1) on monitor DP-2:"), Some(1));
        // 0.57: a named workspace has no number
        assert_eq!(
            workspace("workspace modules (modules) on monitor DP-2:"),
            Some(MODULES)
        );
        assert_eq!(
            workspace("workspace ID -1337 (modules) on monitor DP-2:"),
            Some(MODULES)
        );
        assert_eq!(workspace("\tmonitorID: 0"), None);
        let mut st = State::default();
        for id in [3, MODULES, -98, 1] {
            add(&mut st, id);
        }
        assert_eq!(st.workspaces, [1, 3, MODULES]);
        assert_eq!(
            Dispatch::Workspace(MODULES).legacy(),
            "dispatch workspace name:modules"
        );
    }

    #[test]
    fn dispatch_forms() {
        assert_eq!(
            Dispatch::Workspace(2).lua(),
            r#"dispatch hl.dsp.focus({ workspace = "2" })"#
        );
        assert_eq!(Dispatch::Workspace(2).legacy(), "dispatch workspace 2");
        assert_eq!(Dispatch::Fullscreen.legacy(), "dispatch fullscreen 0");
    }
}
