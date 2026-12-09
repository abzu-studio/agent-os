//! The mixer tab: aosmix's shared state (`aosmix::mix`) over the WebSocket.
//!
//! To the page: `[0, 24 meter bytes]` (L/R per channel, -60..0 dB as 0..255)
//! when they move, and `[1, rec bits, preset bits, 0, params]` (the 384-byte
//! param block) when anything changes, from here or from the desktop window.
//! From the page: `[0, c, k, 0, f32]` set a param, `[1, c, 0, 0, u32]` toggle
//! flag bits, `[2, b]` record bus b, `[3, i]` load preset i, `[4, i]` save it.

use std::io;
use std::time::{Duration, Instant};

use aosmix::mix::{self, BUS, DENOISE, FLAGS, MONO, MUTE, N, REMOTE, SOLO, Shared};

/// Flags a client may toggle: strip buttons and the six bus routes.
const TOGGLES: u32 = MUTE | SOLO | MONO | DENOISE | (0x3f << 8);

struct Mixer {
    s: &'static Shared,
    seen: Vec<u8>,
    rec: [bool; BUS],
    level: [f32; 2 * N],
    sent: [u8; 2 * N],
    tick: Instant,
    save: Option<Instant>,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let s = Shared::open()?;
    for c in 0..2 * N {
        s.take(REMOTE, c / 2, c % 2);
    }
    Ok(Box::new(Mixer {
        s,
        seen: Vec::new(),
        rec: mix::recording(),
        level: [0.0; 2 * N],
        sent: [0; 2 * N],
        tick: Instant::now(),
        save: None,
    }))
}

fn bits(b: &[bool]) -> u8 {
    b.iter().rev().fold(0, |a, &on| a << 1 | on as u8)
}

impl Mixer {
    fn state(&self) -> Vec<u8> {
        let mut v = vec![1, bits(&self.rec), bits(&mix::presets()), 0];
        v.extend(&self.seen);
        v
    }
}

impl crate::Module for Mixer {
    fn hello(&mut self) -> Vec<u8> {
        self.seen = self.s.bytes();
        self.state()
    }

    fn msg(&mut self, m: &[u8]) {
        let (c, k) = (
            m.get(1).map_or(N, |&c| c as usize),
            m.get(2).map_or(0, |&k| k as usize),
        );
        let v = m
            .get(4..8)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        match m.first() {
            Some(0) if c < N && k < FLAGS && f32::from_bits(v).is_finite() => {
                self.s.param(c, k, f32::from_bits(v))
            }
            Some(1) if c < N => self.s.toggle(c, v & TOGGLES),
            Some(2) if c < BUS => {
                if mix::record(c, !self.rec[c]).is_ok() {
                    self.rec[c] ^= true;
                }
                self.seen.clear();
                return;
            }
            Some(3) if c < 4 => _ = self.s.preset(c),
            Some(4) if c < 4 => {
                self.s.save(&(c + 1).to_string());
                self.seen.clear();
                return;
            }
            _ => return,
        }
        self.save = Some(Instant::now() + Duration::from_secs(1));
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.save.is_some_and(|t| t <= Instant::now()) {
            self.save = None;
            self.s.save("live");
        }
        let b = self.s.bytes();
        if b != self.seen {
            self.seen = b;
            out.push(self.state());
        }
        // Peaks fall about 20 dB per 300 ms between readings, as in the window.
        let k = 0.1f32.powf(self.tick.elapsed().as_secs_f32() / 0.3);
        self.tick = Instant::now();
        let mut f = vec![0];
        for (i, l) in self.level.iter_mut().enumerate() {
            *l = (*l * k).max(self.s.take(REMOTE, i / 2, i % 2));
            f.push(((20.0 * l.log10() + 60.0) * 255.0 / 60.0).clamp(0.0, 255.0) as u8);
        }
        if f[1..] != self.sent {
            self.sent.copy_from_slice(&f[1..]);
            out.push(f);
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        if self.save.is_some() {
            self.s.save("live");
        }
    }
}
