//! The `agent` source: your agents' state as an Instrument panel (corner ticks,
//! mono caps, a still scope trace), drawn by the OS kit on the CPU only when
//! the state changes and pushed to the compositor as one frame.

use aoskit::draw::{Canvas, Rgba};
use aoskit::{Trace, theme::Theme};

pub const W: usize = 720;
pub const H: usize = 144;

/// One BGRA frame for state 0 idle, 1 working, 2 asking you, in the theme's
/// colours (read again each time, so a theme switch shows on the next change).
pub fn frame(state: u8) -> Vec<u8> {
    static FONT: std::sync::OnceLock<Option<ab_glyph::FontVec>> = std::sync::OnceLock::new();
    let font = FONT.get_or_init(|| aoskit::font("")).as_ref();
    let t = &Theme::load();
    let mut buf = vec![0u8; W * H * 4];
    let mut c = Canvas {
        buf: &mut buf,
        w: W,
        h: H,
    };
    let (col, kind, what) = match state {
        2 => (t.signal, Trace::Wait, "Agent asks you"),
        1 => (t.accent, Trace::Run, "Agent working"),
        _ => (t.dim, Trace::Flat, "Agent idle"),
    };
    let col = Rgba::hex(col, 1.0);
    c.panel(0, 0, W, H, Rgba::hex(t.dark, 1.0));
    c.ticks((0.0, 0.0, W as f32, H as f32), 16.0, 3.0, col);
    if let Some(f) = font {
        c.caps(f, 26.0, 32.0, 40.0, what, Rgba::hex(t.text, 1.0));
    }
    c.trace((32.0, 70.0, W as f32 - 64.0, 52.0), kind, 0.0, 3.0, col);
    buf
}
