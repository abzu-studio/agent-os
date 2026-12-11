//! ~/.config/aoscast/config: `key = value` lines, all optional. Written by
//! `aoscast set`, Settings or the companion tab; read at each start, so a
//! change applies to the next recording or stream. The stream key is never
//! here: it lives in the keyring (`aoscast key`).

use std::path::PathBuf;

pub struct Cfg {
    /// rtmp://, rtmps:// or srt:// ingest URL, without the key.
    pub server: String,
    /// Video kbit/s.
    pub bitrate: u32,
    pub fps: u32,
    /// Output size; None keeps the screen's own.
    pub size: Option<(u32, u32)>,
    /// auto, nvenc, vaapi or x264.
    pub encoder: String,
    /// PipeWire/Pulse source names, `default` or `off`.
    pub desktop: String,
    pub mic: String,
    pub dir: PathBuf,
    /// Audio kbit/s.
    pub audio: u32,
}

/// What `aoscast set` accepts, and what each takes.
pub const KEYS: [(&str, &str); 9] = [
    ("server", "rtmp://, rtmps:// or srt:// URL"),
    ("bitrate", "video kbit/s, 500-100000"),
    ("fps", "10-240"),
    ("size", "WIDTHxHEIGHT or native"),
    ("encoder", "auto, nvenc, vaapi or x264"),
    ("desktop", "default, off or an output's monitor source name"),
    ("mic", "default, off or a source name"),
    ("dir", "folder for recordings"),
    ("audio", "audio kbit/s, 64-320"),
];

fn path() -> PathBuf {
    crate::home().join(".config/aoscast/config")
}

fn size(v: &str) -> Option<(u32, u32)> {
    let (w, h) = v.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?)).filter(|&(w, h)| w >= 160 && h >= 120)
}

fn valid(k: &str, v: &str) -> bool {
    let n = |lo: u32, hi: u32| v.parse::<u32>().is_ok_and(|n| (lo..=hi).contains(&n));
    match k {
        "server" => {
            v.is_empty()
                || ["rtmp://", "rtmps://", "srt://"]
                    .iter()
                    .any(|p| v.starts_with(p))
        }
        "bitrate" => n(500, 100_000),
        "fps" => n(10, 240),
        "size" => v == "native" || size(v).is_some(),
        "encoder" => ["auto", "nvenc", "vaapi", "x264"].contains(&v),
        "audio" => n(64, 320),
        "desktop" | "mic" | "dir" => !v.is_empty(),
        _ => false,
    }
}

pub fn load() -> Cfg {
    let mut c = Cfg {
        server: String::new(),
        bitrate: 8000,
        fps: 60,
        size: None,
        encoder: "auto".into(),
        desktop: "default".into(),
        mic: "default".into(),
        dir: crate::home().join("Videos/Cast"),
        audio: 160,
    };
    for l in std::fs::read_to_string(path()).unwrap_or_default().lines() {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if l.trim_start().starts_with('#') || !valid(k, v) {
            continue;
        }
        match k {
            "server" => c.server = v.into(),
            "bitrate" => c.bitrate = v.parse().unwrap_or(c.bitrate),
            "fps" => c.fps = v.parse().unwrap_or(c.fps),
            "size" => c.size = size(v),
            "encoder" => c.encoder = v.into(),
            "desktop" => c.desktop = v.into(),
            "mic" => c.mic = v.into(),
            "dir" => {
                c.dir = v
                    .strip_prefix("~/")
                    .map_or(v.into(), |r| crate::home().join(r))
            }
            "audio" => c.audio = v.parse().unwrap_or(c.audio),
            _ => {}
        }
    }
    c
}

/// Change one key in the file, keeping the other lines.
pub fn set(k: &str, v: &str) -> Result<(), String> {
    if !valid(k, v) {
        let what = KEYS
            .iter()
            .find(|x| x.0 == k)
            .map_or("no such key", |x| x.1);
        return Err(format!("{k}: {what}"));
    }
    let p = path();
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let mut out: Vec<String> = old
        .lines()
        .filter(|l| l.split_once('=').is_none_or(|(a, _)| a.trim() != k))
        .map(String::from)
        .collect();
    out.push(format!("{k} = {v}"));
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
    std::fs::write(&p, out.join("\n") + "\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_values() {
        assert!(valid("server", "rtmp://live.example.com/app"));
        assert!(valid("server", "srt://ingest.example.com:9000"));
        assert!(!valid("server", "http://example.com"));
        assert!(valid("size", "1920x1080") && valid("size", "native"));
        assert!(!valid("size", "1920") && !valid("bitrate", "10"));
        assert!(!valid("nope", "1"));
        assert_eq!(size("2560x1440"), Some((2560, 1440)));
    }
}
