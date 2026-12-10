//! The mixer tab: aosmix's shared state (`aosmix::mix`) over the WebSocket.
//!
//! To the page: `[0, 24 meter bytes]` (L/R per channel, -60..0 dB as 0..255)
//! when they move, and `[1, rec bits, preset bits, low, params]` (the 384-byte
//! param block) when anything changes, from here or from the desktop window.
//! From the page: `[0, c, k, 0, f32]` set a param, `[1, c, 0, 0, u32]` toggle
//! flag bits, `[2, b]` record bus b, `[3, i]` load preset i, `[4, i]` save it,
//! `[5, c, i]` send strip c to its device choice i, `[6, s, 0, 0, u32 app]`
//! move an app into strip s (3-5; anything else sends it back to the default
//! device), `[7]` toggle low latency. Apps and devices, from the sound
//! server, go out as `[2, JSON]` when they change:
//! `{"apps":[[id,"name",strip, or -1 direct, -2 paused],..],"sub":[12 card subtitles],"dev":[[picked, "choice",..] for Mic, In 2, In 3, A1-A3]}`.

use std::io;
use std::time::{Duration, Instant};

use crate::js;
use aosmix::mix::{self, BUS, DENOISE, FLAGS, MONO, MUTE, N, REMOTE, SOLO, Shared};
use aosmix::pa::{self, Conn, Model, Set};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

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
    /// The apps frame last sent: the server reports far more changes than the page shows.
    apps_sent: Vec<u8>,
    /// The sound server, for apps and devices; None if it is not running.
    pa: Option<(Conn, Model)>,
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
        apps_sent: Vec::new(),
        pa: Conn::watch("aospad")
            .and_then(|mut c| Model::load(&mut c).map(|m| (c, m)))
            .ok(),
    }))
}

fn bits(b: &[bool]) -> u8 {
    b.iter().rev().fold(0, |a, &on| a << 1 | on as u8)
}

impl Mixer {
    fn apps(&self) -> Option<Vec<u8>> {
        let m = &self.pa.as_ref()?.1;
        let apps: Vec<String> = m
            .apps
            .iter()
            .map(|a| {
                format!(
                    "[{},{},{}]",
                    a.idx,
                    js(&a.name),
                    match a.gone {
                        Some(_) => -2,
                        None => a.strip.map_or(-1, |s| s as i32),
                    }
                )
            })
            .collect();
        let sub: Vec<String> = m.sub.iter().map(|s| js(s)).collect();
        // Each device slot's choices, as the window's picker lists them.
        let dev: Vec<String> = (0..6)
            .map(|d| {
                let c = m.choices(d);
                let on = c.iter().position(|x| x.0 == m.pick[d]).unwrap_or(0);
                let l: Vec<String> = c.iter().map(|x| js(&x.1)).collect();
                format!("[{on},{}]", l.join(","))
            })
            .collect();
        let mut v = vec![2];
        v.extend(
            format!(
                r#"{{"apps":[{}],"sub":[{}],"dev":[{}]}}"#,
                apps.join(","),
                sub.join(","),
                dev.join(",")
            )
            .bytes(),
        );
        Some(v)
    }

    fn state(&self) -> Vec<u8> {
        let mut v = vec![
            1,
            bits(&self.rec),
            bits(&mix::presets()),
            self.s.low_latency() as u8,
        ];
        v.extend(&self.seen);
        v
    }
}

impl crate::Module for Mixer {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.seen = self.s.snapshot();
        [Some(self.state()), self.apps()]
            .into_iter()
            .flatten()
            .collect()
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
            Some(5 | 6) => {
                if let Some((conn, model)) = &mut self.pa {
                    let set = if m[0] == 5 {
                        pa::dev_slot(c)
                            .and_then(|d| Some(Set::Device(d, model.choices(d).get(k)?.0.clone())))
                    } else {
                        Some(Set::App(v, (3..6).contains(&c).then_some(c)))
                    };
                    if let Some(set) = set
                        && let Err(e) = pa::apply(conn, model, set)
                    {
                        eprintln!("aospad: {e}");
                    }
                }
                return;
            }
            Some(7) => {
                self.s.set_low_latency(!self.s.low_latency());
                self.seen.clear();
                return;
            }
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
        // Sound-server events: re-read apps and devices when they changed.
        if let Some((conn, _)) = &mut self.pa {
            let now = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            while conn.buffered()
                || poll(&mut [PollFd::new(conn.fd(), PollFlags::IN)], Some(&now))
                    .is_ok_and(|n| n > 0)
            {
                if conn.packet().is_err() {
                    self.pa = None;
                    break;
                }
            }
            if let Some((conn, model)) = &mut self.pa
                && (model.expire() | (conn.changed && model.reload(conn).is_ok()))
                && let Some(a) = self.apps().filter(|a| *a != self.apps_sent)
            {
                self.apps_sent.clone_from(&a);
                out.push(a);
            }
        }
        let b = self.s.snapshot();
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
