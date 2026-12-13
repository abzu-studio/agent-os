//! The Agent OS Instrument kit: the look every panel, the bar and the cards share.
//!
//! Instrument reads like a precision instrument: flat ink surfaces on a hairline grid,
//! square corner ticks where other kits draw borders, monospace capitals for labels,
//! segmented meters for every level, OFF/ON toggles, and each AI agent drawn as a
//! live scope trace. Nothing is blurred or refracted, so a redraw is fills and lines.
//!
//! [`draw`] is the software renderer (premultiplied BGRA, little endian), [`theme`]
//! the colours, [`font`] the one typeface, [`a11y`] the accessibility settings every
//! tool honours, [`reader`] the screen reader's view of a tool. Lengths are logical
//! pixels unless noted.

pub mod a11y;
pub mod b64;
pub mod draw;
pub mod keys;
pub mod reader;
#[cfg(feature = "shm")]
pub mod scale;
#[cfg(feature = "shm")]
pub mod shm;
pub mod theme;

/// A damped spring: position and velocity.
#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    /// One step toward `target` (`omega` speed, `zeta` damping, 1 = critical).
    /// False once it has settled there.
    /// With reduced motion ([`a11y::still`]) it lands at once.
    pub fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) -> bool {
        if a11y::still() {
            *self = Spring { x: target, v: 0.0 };
            return false;
        }
        let d = self.x - target;
        if zeta > 0.9995 {
            let b = self.v + omega * d;
            let e = (-omega * dt).exp();
            self.x = target + (d + b * dt) * e;
            self.v = (self.v - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.v + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let x = (d * c + b * s) * e;
            self.x = target + x;
            self.v = e * wd * (b * c - d * s) - zeta * omega * x;
        }
        let settled =
            (self.x - target).abs() < 5e-4 * target.abs().max(1.0) && self.v.abs() < 0.005;
        if settled {
            *self = Spring { x: target, v: 0.0 };
        }
        !settled
    }
}

/// Presses settle without bounce (speed 16, critically damped): an instrument, not jelly.
pub const PRESS: (f32, f32) = (16.0, 1.0);

// The design language, shared by every surface (panels, bar, cards, and mirrored in
// hyprland.lua and the wofi, GTK, hyprlock and companion app styles): square, no
// borders, corner ticks, mono caps, segmented meters, motion that snaps and settles.

/// Something that moves to a new place (a selection, a marker): quick, no overshoot.
/// Same feel as the `instrument` curve in hyprland.lua.
pub const MOVE: (f32, f32) = (22.0, 1.0);
/// A tint fading in or out (hover, focus): critically damped, no overshoot.
pub const FADE: (f32, f32) = (26.0, 1.0);
/// Spacing step in logical pixels: every gap and padding is a multiple of it.
pub const STEP: f32 = 4.0;
/// How often a working agent's trace steps: 15 times a second, a scope's stepped
/// sweep, at half the wakeups of 30. Only the trace's own pixels are drawn again
/// ([`draw::LiveTrace`]), and only while an agent works and the trace is seen.
pub const PULSE_FRAME: std::time::Duration = std::time::Duration::from_millis(66);
/// Every this many steps, the trace asks the compositor to say when it shows the step
/// (a frame callback), and waits for that before going on: a hidden or locked trace
/// stops within a quarter second, and the other steps cost no callback wakeup.
pub const SEEN_EVERY: u32 = 4;

/// Where a working agent's trace is in its beat (0..1): one beat a second on the wall
/// clock, so the bar and the cards beat together. With reduced motion, a still
/// quarter beat: callers stop stepping it ([`beats`]).
pub fn pulse() -> f32 {
    if a11y::still() {
        return 0.25;
    }
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (t.as_millis() % 1000) as f32 / 1000.0
}

/// Also send panics to the journal. A program Hyprland starts has no terminal, so
/// with `panic = "abort"` its last words would otherwise go nowhere.
pub fn log_panics(name: &'static str) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        journal(name, 2, &info.to_string());
        prev(info);
    }));
}

/// One line to the systemd journal (its native socket, no library), as `name`, at
/// syslog `priority` (2 critical, 3 error, 5 notice); also to stderr.
pub fn journal(name: &str, priority: u8, msg: &str) {
    eprintln!("{name}: {msg}");
    let m = format!(
        "SYSLOG_IDENTIFIER={name}\nPRIORITY={priority}\nMESSAGE={}\n",
        msg.replace('\n', " | ")
    );
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        let _ = s.send_to(m.as_bytes(), "/run/systemd/journal/socket");
    }
}

/// Whether working agents' traces move (not under reduced motion): schedule
/// [`PULSE_FRAME`]s only while this holds.
pub fn beats() -> bool {
    !a11y::still()
}

/// Hover and selection tints: foreground at this alpha over the panel.
pub const HOVER: f32 = 0.06;
pub const SELECTED: f32 = 0.10;
/// Letter spacing of capital labels, in ems.
pub const TRACK: f32 = 0.14;

/// `a` to `b` by `t` (0..1), per channel of 0xRRGGBB.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    (0..3).fold(0, |o, i| {
        let (x, y) = ((a >> (16 - 8 * i)) & 255, (b >> (16 - 8 * i)) & 255);
        o | ((lerp(x as f32, y as f32, t) + 0.5) as u32) << (16 - 8 * i)
    })
}

/// The deep end of the accent gradient for a theme without `accent_deep`: the accent
/// sunk halfway to black, so active fills still rise from pigment to light.
pub fn deep(accent: u32) -> u32 {
    mix(accent, 0, 0.55)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// What an agent is doing, drawn as a scope trace ([`draw::Canvas::trace`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trace {
    /// Calling tools: a heartbeat of spikes, one per beat.
    Run,
    /// Thinking or writing: a smooth sine.
    Think,
    /// Waiting for the user: a square wave in the warning colour.
    Wait,
    /// Failed: flat with one spike, in the error colour.
    Fail,
    /// Done or idle: a flat line.
    Flat,
}

/// The kit's typeface: JetBrains Mono (Medium), else fontconfig's monospace.
/// `configured` (a path) wins when it loads. Reads a font file: cache the result.
pub fn font(configured: &str) -> Option<ab_glyph::FontVec> {
    let load =
        |p: &str, i: u32| ab_glyph::FontVec::try_from_vec_and_index(std::fs::read(p).ok()?, i).ok();
    // Lazily: the configured file, the distro's own (ttf-jetbrains-mono-nerd),
    // and only then fontconfig, a process spawn, for anything else.
    [
        configured,
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Medium.ttf",
    ]
    .into_iter()
    .filter(|p| !p.is_empty())
    .find_map(|p| load(p, 0))
    .or_else(|| {
        let o = std::process::Command::new("fc-match")
            .args(["-f", "%{file}\n%{index}", "monospace:medium"])
            .output()
            .ok()?;
        let p = String::from_utf8(o.stdout).ok()?;
        let (f, i) = p.split_once('\n')?;
        load(f, i.parse().unwrap_or(0))
    })
}

/// Wakes when the Agent OS theme changes: inotify on `~/.config/agent-os`,
/// where `scripts/theme` relinks `theme`. Poll it beside the Wayland socket;
/// when it is readable call [`ThemeWatch::fired`], then reload the colours.
/// It also fires when a file there is created or removed (a switch such as
/// `cards-off`). Without that folder it never fires.
pub struct ThemeWatch(rustix::fd::OwnedFd);

impl ThemeWatch {
    pub fn new() -> rustix::io::Result<Self> {
        use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
        let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let dir = std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
            .join(".config/agent-os");
        let _ = add_watch(
            &fd,
            dir,
            WatchFlags::CREATE | WatchFlags::MOVED_TO | WatchFlags::DELETE,
        );
        Ok(Self(fd))
    }

    /// Drain the events; true if there were any.
    pub fn fired(&self) -> bool {
        let mut b = [0u8; 1024];
        let mut any = false;
        while rustix::io::read(&self.0, &mut b).is_ok_and(|n| n > 0) {
            any = true;
        }
        any
    }
}

impl rustix::fd::AsFd for ThemeWatch {
    fn as_fd(&self) -> rustix::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}
