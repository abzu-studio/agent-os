//! CPU, memory and processes from /proc, sampled only while the window shows.
//! One read of /proc/stat and /proc/meminfo, and one of /proc/<pid>/stat per
//! process; a process's full name (its cmdline) is read once, when it appears.

use std::collections::HashMap;
use std::fs::read_to_string;

/// Seconds of history the graphs show.
pub const HIST: usize = 60;

pub struct Proc {
    pub pid: i32,
    pub name: String,
    /// Share of the whole CPU (0..1), over the last sample.
    pub cpu: f32,
    /// Resident memory, bytes.
    pub mem: u64,
    /// GPU memory, bytes (NVIDIA only).
    pub gpu: u64,
}

/// A ring of the last `HIST` samples (0..1), oldest first through `iter`.
#[derive(Default)]
pub struct Hist {
    v: Vec<f32>,
    at: usize,
}

impl Hist {
    pub fn push(&mut self, x: f32) {
        if self.v.len() < HIST {
            self.v.push(x);
        } else {
            self.v[self.at] = x;
            self.at = (self.at + 1) % HIST;
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = f32> + '_ {
        self.v[self.at..].iter().chain(&self.v[..self.at]).copied()
    }
}

#[derive(Default)]
pub struct Sys {
    pub cpu: f32,
    pub cores: Vec<f32>,
    /// CPU package temperature, °C, where a sensor driver reports it.
    pub temp: Option<f32>,
    pub mem: (u64, u64),
    pub swap: (u64, u64),
    pub uptime: u64,
    /// CPU package power, watts, from RAPL where it is readable.
    pub watts: Option<f32>,
    /// Load average over the last minute.
    pub load: f32,
    pub cpu_hist: Hist,
    pub mem_hist: Hist,
    pub procs: Vec<Proc>,
    /// Per CPU line of /proc/stat: (busy, total) jiffies at the last sample.
    last: Vec<(u64, u64)>,
    /// pid -> (cpu jiffies, name) at the last sample.
    seen: HashMap<i32, (u64, String)>,
    sensor: Option<String>,
    /// RAPL package counter: its file, the last reading (µJ) and when.
    rapl: Option<(String, u64, std::time::Instant)>,
    page: u64,
}

impl Sys {
    pub fn new() -> Self {
        Sys {
            sensor: cpu_sensor(),
            rapl: rapl(),
            page: rustix::param::page_size() as u64,
            ..Default::default()
        }
    }

    pub fn sample(&mut self) {
        let stat = read_to_string("/proc/stat").unwrap_or_default();
        let lines: Vec<(u64, u64)> = stat
            .lines()
            .take_while(|l| l.starts_with("cpu"))
            .map(|l| {
                let n: Vec<u64> = l
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|x| x.parse().ok())
                    .collect();
                let total: u64 = n.iter().take(8).sum();
                (
                    total - n.get(3).unwrap_or(&0) - n.get(4).unwrap_or(&0),
                    total,
                )
            })
            .collect();
        let load = |(b, t): (u64, u64), (b0, t0): (u64, u64)| {
            (b.saturating_sub(b0)) as f32 / (t.saturating_sub(t0)).max(1) as f32
        };
        let first = self.last.len() != lines.len();
        let prev = if first {
            lines.clone()
        } else {
            std::mem::take(&mut self.last)
        };
        let mut l = lines.iter().zip(&prev).map(|(a, b)| load(*a, *b));
        self.cpu = l.next().unwrap_or(0.0);
        self.cores = l.collect();
        // Jiffies the whole CPU ran since the last sample, for the processes' share.
        let span = lines
            .first()
            .map_or(1, |a| a.1.saturating_sub(prev[0].1).max(1)) as f32;
        self.last = lines;

        let mi = read_to_string("/proc/meminfo").unwrap_or_default();
        let kb = |k: &str| {
            mi.lines()
                .find_map(|l| {
                    l.strip_prefix(k)?
                        .trim_start_matches(':')
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
                .unwrap_or(0)
                * 1024
        };
        let (total, swap) = (kb("MemTotal"), kb("SwapTotal"));
        self.mem = (total - kb("MemAvailable"), total);
        self.swap = (swap - kb("SwapFree"), swap);
        self.uptime = read_to_string("/proc/uptime")
            .ok()
            .and_then(|u| u.split('.').next()?.parse().ok())
            .unwrap_or(0);
        self.load = read_to_string("/proc/loadavg")
            .ok()
            .and_then(|l| l.split(' ').next()?.parse().ok())
            .unwrap_or(0.0);
        self.watts = self.rapl.as_mut().and_then(|(f, last, at)| {
            let uj: u64 = read_to_string(&*f).ok()?.trim().parse().ok()?;
            let dt = at.elapsed().as_secs_f32();
            let w = (uj >= *last && *last > 0).then(|| (uj - *last) as f32 / 1e6 / dt);
            (*last, *at) = (uj, std::time::Instant::now());
            w
        });
        self.temp = self
            .sensor
            .as_ref()
            .and_then(|p| Some(read_to_string(p).ok()?.trim().parse::<f32>().ok()? / 1000.0));
        if !first {
            self.cpu_hist.push(self.cpu);
            self.mem_hist
                .push(self.mem.0 as f32 / self.mem.1.max(1) as f32);
        }

        let mut seen = HashMap::with_capacity(self.seen.len());
        self.procs.clear();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            let Ok(st) = read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            // Fields after "(comm)": state is 0, utime 11, stime 12, rss 21.
            let Some((head, rest)) = st.rsplit_once(')') else {
                continue;
            };
            let f: Vec<&str> = rest.split_whitespace().collect();
            let num = |i: usize| f.get(i).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
            let rss = num(21);
            if rss == 0 {
                continue; // kernel threads and zombies
            }
            let ticks = num(11) + num(12);
            let (t0, name) = match self.seen.remove(&pid) {
                Some((t, n)) => (t.min(ticks), n),
                None => (if first { ticks } else { 0 }, name(pid, head)),
            };
            self.procs.push(Proc {
                pid,
                cpu: (ticks - t0) as f32 / span,
                mem: rss * self.page,
                gpu: 0,
                name: name.clone(),
            });
            seen.insert(pid, (ticks, name));
        }
        self.seen = seen;
    }
}

/// A process's name: its executable's file name from the command line (comm
/// is cut to 15 characters, and Wine names it after the main thread, such as
/// "GameThread"), or comm for processes that rewrote their command line.
fn name(pid: i32, head: &str) -> String {
    let comm = head.split_once('(').map_or("", |c| c.1);
    let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let exe = cmd.split(|&b| b == 0).next().unwrap_or_default();
    let exe = String::from_utf8_lossy(exe);
    let base = exe
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".exe");
    if base.is_empty() || base.contains(' ') || base.starts_with('-') {
        comm.into()
    } else {
        base.into()
    }
}

/// The CPU package's energy counter (Intel and AMD both use intel-rapl), when
/// it can be read: the kernel keeps it root-only unless the distro allows it.
fn rapl() -> Option<(String, u64, std::time::Instant)> {
    let f = "/sys/class/powercap/intel-rapl:0/energy_uj".to_owned();
    read_to_string(&f).ok()?;
    Some((f, 0, std::time::Instant::now()))
}

/// The CPU package sensor (coretemp, k10temp, zenpower), found once.
fn cpu_sensor() -> Option<String> {
    std::fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .find_map(|h| {
            let p = h.path();
            let n = read_to_string(p.join("name")).ok()?;
            matches!(n.trim(), "coretemp" | "k10temp" | "zenpower")
                .then(|| p.join("temp1_input").to_string_lossy().into_owned())
        })
}
