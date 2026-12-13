//! Hyprland's request socket: one command per connection.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

fn sock() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let rt = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    let d = PathBuf::from(rt).join("hypr").join(&sig);
    Some(
        if d.exists() {
            d
        } else {
            PathBuf::from("/tmp/hypr").join(sig)
        }
        .join(".socket.sock"),
    )
}

pub fn ask(cmd: &str) -> String {
    let r = sock()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
        .and_then(|p| {
            let mut s = UnixStream::connect(p)?;
            s.write_all(cmd.as_bytes())?;
            let mut out = String::new();
            s.read_to_string(&mut out)?;
            Ok(out)
        });
    r.unwrap_or_else(|e| format!("hyprland unreachable: {e}"))
}

pub fn json(cmd: &str) -> serde_json::Value {
    serde_json::from_str(&ask(&format!("j/{cmd}"))).unwrap_or_default()
}

/// Run a Lua dispatcher, e.g. `hl.dsp.focus({ workspace = "3" })`.
pub fn dispatch(lua: &str) -> String {
    ask(&format!("dispatch {lua}"))
}

/// A Lua string literal.
pub fn lua(s: &str) -> String {
    format!("{s:?}")
}

/// Is a game running? A fullscreen window in front, or a Wine/Proton program
/// that isn't one of Windows' own or a launcher.
pub fn gaming() -> bool {
    if json("activewindow")["fullscreen"].as_i64().unwrap_or(0) > 0 {
        return true;
    }
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return false;
    };
    dir.flatten().any(|e| {
        let Ok(c) = std::fs::read(e.path().join("cmdline")) else {
            return false;
        };
        let a0 =
            String::from_utf8_lossy(c.split(|&b| b == 0).next().unwrap_or_default()).to_lowercase();
        a0.ends_with(".exe")
            && ![
                "\\windows\\",
                "launcher",
                "helper",
                "service",
                "crash",
                "steam",
            ]
            .iter()
            .any(|k| a0.contains(k))
    })
}
