//! The mixer's live state: every strip and bus parameter plus the peak
//! meters, in one small shared-memory page (`$XDG_RUNTIME_DIR/aosmix`).
//! The engine (inside PipeWire) reads the parameters and writes the meters;
//! the window and aospad (the iPad companion) do the opposite, each reading
//! its own copy of the meters. Everything is a relaxed atomic, so neither
//! side ever locks or waits, and the audio thread never makes a syscall.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Input strips (3 hardware, 3 virtual), then buses (A1-A3 hardware, B1-B3 virtual).
pub const IN: usize = 6;
pub const BUS: usize = 6;
pub const N: usize = IN + BUS;
pub const NAMES: [&str; N] = [
    "Mic", "In 2", "In 3", "Game", "Chat", "Music", "A1", "A2", "A3", "B1", "B2", "B3",
];

/// Parameters: fader (dB), balance (-1..1), gate and compressor (0..1 knob),
/// 3-band EQ (dB), and the flag bits.
pub const GAIN: usize = 0;
pub const PAN: usize = 1;
pub const GATE: usize = 2;
pub const COMP: usize = 3;
pub const LOW: usize = 4;
pub const MID: usize = 5;
pub const HIGH: usize = 6;
pub const FLAGS: usize = 7;
const P: usize = 8;
/// Fader range in dB; the bottom is silence.
pub const FLOOR: f32 = -60.0;
pub const TOP: f32 = 12.0;

pub const MUTE: u32 = 1;
pub const SOLO: u32 = 2;
pub const MONO: u32 = 4;
pub const DENOISE: u32 = 8;
/// Input strip -> bus `b` route bit.
pub const fn route(b: usize) -> u32 {
    256 << b
}

const MAGIC: u32 = u32::from_le_bytes(*b"aos3");
/// Meter readers: the window, aospad.
pub const WINDOW: usize = 0;
pub const REMOTE: usize = 1;

#[repr(C)]
#[derive(Default)]
pub struct Shared {
    magic: AtomicU32,
    p: [[AtomicU32; P]; N],
    meter: [[[AtomicU32; 2]; N]; 2],
}

impl Shared {
    pub fn get(&self, c: usize, k: usize) -> f32 {
        f32::from_bits(self.p[c][k].load(Relaxed))
    }
    pub fn set(&self, c: usize, k: usize, v: f32) {
        self.p[c][k].store(v.to_bits(), Relaxed);
    }
    pub fn flags(&self, c: usize) -> u32 {
        self.p[c][FLAGS].load(Relaxed)
    }
    pub fn toggle(&self, c: usize, f: u32) {
        self.p[c][FLAGS].fetch_xor(f, Relaxed);
    }
    /// Set a parameter, clamped to its range.
    pub fn param(&self, c: usize, k: usize, v: f32) {
        let (lo, hi) = range(k);
        self.set(c, k, v.clamp(lo, hi));
    }
    /// Raise a meter for every reader (non-negative floats order like their bits).
    pub fn peak(&self, c: usize, side: usize, v: f32) {
        for m in &self.meter {
            m[c][side].fetch_max(v.to_bits(), Relaxed);
        }
    }
    /// The highest peak since `reader`'s last call.
    pub fn take(&self, reader: usize, c: usize, side: usize) -> f32 {
        f32::from_bits(self.meter[reader][c][side].swap(0, Relaxed))
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.p
            .iter()
            .flatten()
            .flat_map(|a| a.load(Relaxed).to_le_bytes())
            .collect()
    }
    /// Save the mix as `live` or a preset.
    pub fn save(&self, name: &str) {
        let path = state(name);
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        if let Err(e) = std::fs::write(&path, self.bytes()) {
            eprintln!("aosmix: {}: {e}", path.display());
        }
    }
    /// Load preset `i` (0..4); false if it was never saved.
    pub fn preset(&self, i: usize) -> bool {
        std::fs::read(state(&(i + 1).to_string())).is_ok_and(|b| {
            self.load(&b);
            true
        })
    }

    /// Load a saved state, or the defaults when `b` is not one.
    pub fn load(&self, b: &[u8]) {
        let ok = b.len() == N * P * 4;
        for (i, a) in self.p.iter().flatten().enumerate() {
            let (c, k) = (i / P, i % P);
            a.store(
                if ok {
                    u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
                } else if k == FLAGS {
                    // Mic to B1 (the stream mic), denoised; virtual inputs to A1.
                    [DENOISE | route(3), 0, 0, route(0), route(0), route(0)]
                        .get(c)
                        .copied()
                        .unwrap_or(0)
                } else {
                    0
                },
                Relaxed,
            );
        }
    }

    /// Map the live state, creating it from the saved state (or defaults)
    /// the first time. One mapping per process, never unmapped.
    pub fn open() -> std::io::Result<&'static Self> {
        static S: OnceLock<&'static Shared> = OnceLock::new();
        if let Some(s) = S.get() {
            return Ok(s);
        }
        use std::os::unix::fs::OpenOptionsExt;
        let len = size_of::<Self>();
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(runtime())?;
        let fresh = f.metadata()?.len() != len as u64;
        if fresh {
            f.set_len(0)?;
            f.set_len(len as u64)?;
        }
        let s = map(&f, len)?;
        if fresh || s.magic.load(Relaxed) != MAGIC {
            s.load(&std::fs::read(state("live")).unwrap_or_default());
            s.magic.store(MAGIC, Relaxed);
        }
        Ok(S.get_or_init(|| s))
    }
}

#[allow(unsafe_code)]
fn map(f: &std::fs::File, len: usize) -> std::io::Result<&'static Shared> {
    use rustix::mm::{MapFlags, ProtFlags, mmap};
    // SAFETY: a shared mapping of exactly size_of::<Shared>() bytes, never
    // unmapped. Shared is only atomics, valid for any bit pattern, and
    // atomics are the right tool for memory other processes write.
    unsafe {
        let p = mmap(
            std::ptr::null_mut(),
            len,
            ProtFlags::READ | ProtFlags::WRITE,
            MapFlags::SHARED,
            f,
            0,
        )?;
        Ok(&*p.cast::<Shared>())
    }
}

fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("aosmix")
}

/// Saved state: `live` (the current mix) and presets `1`..`4`.
pub fn state(name: &str) -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(
            || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"),
            PathBuf::from,
        )
        .join("aosmix")
        .join(name)
}

/// Which of presets 1-4 exist.
pub fn presets() -> [bool; 4] {
    std::array::from_fn(|i| state(&(i + 1).to_string()).exists())
}

/// (min, max) of a parameter; every default is 0.
pub fn range(k: usize) -> (f32, f32) {
    match k {
        GATE | COMP => (0.0, 1.0),
        PAN => (-1.0, 1.0),
        GAIN => (FLOOR, TOP),
        _ => (-12.0, 12.0),
    }
}

/// Buses being recorded: their pw-record carries `node.name=aosrec.<bus>`.
pub fn recording() -> [bool; BUS] {
    let mut r = [false; BUS];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(c) = std::fs::read(e.path().join("cmdline")) else {
            continue;
        };
        for (b, on) in r.iter_mut().enumerate() {
            let tag = format!("node.name=aosrec.{}", NAMES[IN + b]);
            *on |= c.windows(tag.len()).any(|w| w == tag.as_bytes());
        }
    }
    r
}

/// Start or stop recording bus `b` to `~/Music/aosmix/<bus>-<time>.flac`.
pub fn record(b: usize, on: bool) -> std::io::Result<()> {
    use std::process::Command;
    let tag = format!("node.name=aosrec.{}", NAMES[IN + b]);
    if on {
        let ch = format!("AUX{},AUX{}", 2 * b, 2 * b + 1);
        Command::new("sh")
            .args(["-c", r#"d=~/Music/aosmix; mkdir -p $d && exec pw-record --target aos.out -P "{ $0 stream.dont-remix=true }" --channels 2 --channel-map $1 $d/$2-$(date +%Y%m%d-%H%M%S).flac"#])
            .args([&tag, &ch, NAMES[IN + b]])
            .spawn()
            .map(drop)
    } else {
        Command::new("pkill")
            .args(["-INT", "-f", &tag])
            .status()
            .map(drop)
    }
}

pub fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}
