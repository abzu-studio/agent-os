//! The home tab's own numbers: CPU, memory, load and uptime, read from /proc
//! once a second while the tab is open (four small reads, no child process).
//! Agents, notifications and the desktop come from the activity and desktop
//! modules, which the page opens beside it.
//!
//! To the page: `{"cpu":0.23,"mem":[used,total],"load":1.2,"up":secs}`.
//! Nothing from the page.

use std::fs;
use std::time::{Duration, Instant};

struct Home {
    /// /proc/stat's (busy, total) jiffies at the last sample.
    prev: (u64, u64),
    at: Instant,
    last: Vec<u8>,
}

pub fn open() -> std::io::Result<Box<dyn crate::Module>> {
    // The first reading averages since boot; later ones, the last second.
    let mut h = Home {
        prev: (0, 0),
        at: Instant::now(),
        last: Vec::new(),
    };
    h.last = h.sample();
    Ok(Box::new(h))
}

/// All CPUs' (busy, total) jiffies.
fn stat() -> (u64, u64) {
    let s = fs::read_to_string("/proc/stat").unwrap_or_default();
    let v: Vec<u64> = s
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse().ok())
        .collect();
    let total = v.iter().take(8).sum();
    // idle and iowait
    (
        total - v.get(3).unwrap_or(&0) - v.get(4).unwrap_or(&0),
        total,
    )
}

/// A /proc file's first number after `key` (all of it for an empty key).
fn first(path: &str, key: &str) -> f64 {
    let s = fs::read_to_string(path).unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0)
}

impl Home {
    fn sample(&mut self) -> Vec<u8> {
        let now = stat();
        let (busy, total) = (now.0 - self.prev.0, now.1 - self.prev.1);
        self.prev = now;
        let mem = |k| first("/proc/meminfo", k) * 1024.0;
        let total_mem = mem("MemTotal:");
        format!(
            r#"{{"cpu":{:.3},"mem":[{},{}],"load":{:.2},"up":{}}}"#,
            busy as f64 / total.max(1) as f64,
            total_mem - mem("MemAvailable:"),
            total_mem,
            first("/proc/loadavg", ""),
            first("/proc/uptime", "") as u64
        )
        .into_bytes()
    }
}

impl crate::Module for Home {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![self.last.clone()]
    }

    fn msg(&mut self, _: &[u8]) {}

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.at.elapsed() >= Duration::from_secs(1) {
            self.at = Instant::now();
            self.last = self.sample();
            out.push(self.last.clone());
        }
    }
}
