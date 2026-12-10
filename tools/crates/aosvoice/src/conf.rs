//! Settings (`~/.config/aosvoice/config`, set from the aostalk module) and
//! the session record the daemon leaves for the module in
//! `$XDG_RUNTIME_DIR/aosvoice/` (`state`, `log`), shared by both binaries.

use std::io::Write;
use std::path::PathBuf;

/// The voice presets: Kokoro blends. The first is the default (J's pick).
pub const VOICES: [(&str, &str); 6] = [
    ("Low", "af_kore:0.6 af_nicole:0.25 am_fenrir:0.15"),
    ("Warm", "af_heart:0.6 af_nova:0.4"),
    ("Rich", "af_bella:0.7 am_michael:0.3"),
    ("British", "bf_isabella:0.65 af_bella:0.35"),
    ("Neutral", "af_nova:0.5 am_puck:0.5"),
    ("Male", "am_michael:0.6 am_fenrir:0.4"),
];
pub const HEAR: [&str; 3] = ["auto", "gpu", "cpu"];
pub const MODELS: [&str; 3] = ["haiku", "sonnet", "opus"];

#[derive(Clone, PartialEq)]
pub struct Conf {
    /// A preset's blend, or any "voice:weight ..." spec.
    pub voice: String,
    /// auto (GPU unless a game runs), gpu or cpu.
    pub hear: String,
    pub model: String,
    pub speak: bool,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn file() -> PathBuf {
    home().join(".config/aosvoice/config")
}

pub fn run_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join("aosvoice")
}

impl Conf {
    pub fn load() -> Conf {
        let mut c = Conf { voice: VOICES[0].1.into(), hear: "auto".into(), model: "sonnet".into(), speak: true };
        for l in std::fs::read_to_string(file()).unwrap_or_default().lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            let v = v.trim().to_string();
            match k.trim() {
                "voice" => c.voice = v,
                "hear" => c.hear = v,
                "model" => c.model = v,
                "speak" => c.speak = v != "off",
                _ => {}
            }
        }
        c
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(file().parent().unwrap())?;
        std::fs::write(file(), format!("voice = {}\nhear = {}\nmodel = {}\nspeak = {}\n",
            self.voice, self.hear, self.model, if self.speak { "on" } else { "off" }))
    }
}

/// One line of the session record: kind (you, act, say, err) and text.
pub fn log(kind: &str, text: &str) {
    let d = run_dir();
    let _ = std::fs::create_dir_all(&d);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(d.join("log")) {
        let _ = writeln!(f, "{kind}\t{}", text.replace(['\n', '\t'], " "));
    }
}

/// What the daemon is doing now ("" once it has exited) and how it hears.
pub fn state(phase: &str, engine: &str) {
    let d = run_dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join("state"), format!("{phase}\t{engine}"));
}
