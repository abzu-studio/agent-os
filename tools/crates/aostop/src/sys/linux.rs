//! The counters on Linux: one read of /proc/stat and /proc/meminfo, one of
//! /proc/<pid>/stat per process; RAPL for power, hwmon for temperature.

use super::{Raw, Sys};
use std::fs::read_to_string;

#[derive(Default)]
pub struct Os {
    /// Per CPU line of /proc/stat: (busy, total) jiffies at the last sample.
    last: Vec<(u64, u64)>,
    sensor: Option<String>,
    page: u64,
}

pub fn init(s: &mut Sys) {
    // rapl() first: it gives up group power before anything is spawned.
    s.rapl = rapl();
    s.os = Os {
        sensor: cpu_sensor(),
        page: rustix::param::page_size() as u64,
        ..Default::default()
    };
    s.boot = boot();
}

/// The whole machine's numbers. Returns the jiffies the whole CPU ran since
/// the last sample, the unit of `Raw::ticks`; None on the first.
pub fn stats(s: &mut Sys) -> Option<f32> {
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
    let first = s.os.last.len() != lines.len();
    let prev = if first {
        lines.clone()
    } else {
        std::mem::take(&mut s.os.last)
    };
    let mut l = lines.iter().zip(&prev).map(|(a, b)| load(*a, *b));
    s.cpu = l.next().unwrap_or(0.0);
    s.cores = l.collect();
    let span = lines
        .first()
        .map_or(1, |a| a.1.saturating_sub(prev[0].1).max(1)) as f32;
    s.os.last = lines;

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
    s.mem = (total - kb("MemAvailable"), total);
    s.swap = (swap - kb("SwapFree"), swap);
    s.uptime = read_to_string("/proc/uptime")
        .ok()
        .and_then(|u| u.split('.').next()?.parse().ok())
        .unwrap_or(0);
    s.load = read_to_string("/proc/loadavg")
        .ok()
        .and_then(|l| l.split(' ').next()?.parse().ok())
        .unwrap_or(0.0);
    let w: Vec<f32> = s.rapl.iter_mut().filter_map(Zone::watts).collect();
    s.watts = (!w.is_empty()).then(|| w.iter().sum());
    s.temp =
        s.os.sensor
            .as_ref()
            .and_then(|p| Some(read_to_string(p).ok()?.trim().parse::<f32>().ok()? / 1000.0));
    (!first).then_some(span)
}

/// Every process in /proc.
pub fn each(os: &Os, mut f: impl FnMut(Raw)) {
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        let Ok(st) = read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        // Fields after "(comm)": state is 0, ppid 1, utime 11, stime 12, rss 21.
        let Some((head, rest)) = st.rsplit_once(')') else {
            continue;
        };
        let f2: Vec<&str> = rest.split_whitespace().collect();
        let num = |i: usize| f2.get(i).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
        f(Raw {
            pid,
            ppid: num(1) as i32,
            ticks: num(11) + num(12),
            rss: num(21) * os.page,
            comm: head.split_once('(').map_or("", |c| c.1),
        });
    }
}

/// The command line, its arguments separated by NULs.
pub fn cmdline(pid: i32) -> Vec<u8> {
    std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default()
}

/// A RAPL energy counter: its open file, the last reading (µJ) and when.
pub struct Zone {
    pub name: String,
    file: std::fs::File,
    last: u64,
    at: std::time::Instant,
}

impl Zone {
    /// A stand-in with no counter behind it, for previews.
    pub fn named(name: &str) -> Option<Self> {
        let file = std::fs::File::open("/dev/null").ok()?;
        let (name, last, at) = (name.into(), 0, std::time::Instant::now());
        Some(Zone {
            name,
            file,
            last,
            at,
        })
    }

    fn watts(&mut self) -> Option<f32> {
        let mut b = [0; 24];
        let n = std::os::unix::fs::FileExt::read_at(&self.file, &mut b, 0).ok()?;
        let uj: u64 = std::str::from_utf8(&b[..n]).ok()?.trim().parse().ok()?;
        let dt = self.at.elapsed().as_secs_f32();
        // A counter that wrapped or was just opened skips one sample.
        let w = (uj >= self.last && self.last > 0).then(|| (uj - self.last) as f32 / 1e6 / dt);
        (self.last, self.at) = (uj, std::time::Instant::now());
        w
    }
}

/// Every RAPL energy counter that adds to the total: the platform (psys, which
/// already holds the packages) where there is one, else each package plus its
/// DRAM. The kernel keeps them from users (Platypus side channel); 70-rapl.rules
/// gives them to group power, which aostop holds setgid only to open them here.
fn rapl() -> Vec<Zone> {
    let zones: Vec<(String, std::fs::File)> = std::fs::read_dir("/sys/class/powercap")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = read_to_string(p.join("name")).ok()?.trim().to_owned();
            Some((name, std::fs::File::open(p.join("energy_uj")).ok()?))
        })
        .collect();
    // Opened: give group power back for good, before any other code runs.
    let g = rustix::process::getgid();
    rustix::thread::set_thread_res_gid(g, g, g).ok();
    let psys = zones.iter().any(|z| z.0 == "psys");
    zones
        .into_iter()
        .filter(|(n, _)| {
            if psys {
                n == "psys"
            } else {
                n.starts_with("package") || n == "dram"
            }
        })
        .map(|(name, file)| Zone {
            name,
            file,
            last: 0,
            at: std::time::Instant::now(),
        })
        .collect()
}

/// The last boot's length from `systemd-analyze` ("Startup finished in … =
/// 1min 2.5s"), read once; None while startup is still running.
fn boot() -> Option<f32> {
    let out = std::process::Command::new("systemd-analyze")
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_boot(std::str::from_utf8(&out.stdout).ok()?)
}

fn parse_boot(s: &str) -> Option<f32> {
    let total = s.lines().next()?.rsplit_once(" = ")?.1;
    total.split_whitespace().try_fold(0.0, |t, x| {
        let (n, k) = if let Some(n) = x.strip_suffix("min") {
            (n, 60.0)
        } else if let Some(n) = x.strip_suffix("ms") {
            (n, 0.001)
        } else {
            (x.strip_suffix('s')?, 1.0)
        };
        Some(t + n.parse::<f32>().ok()? * k)
    })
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

#[cfg(test)]
mod tests {
    #[test]
    fn boot() {
        let p = super::parse_boot;
        let s = "Startup finished in 12.457s (firmware) + 1.407s (loader) + 2.587s (kernel) + 2.696s (userspace) = 19.149s \ngraphical.target reached";
        assert_eq!(p(s), Some(19.149));
        assert_eq!(
            p("Startup finished in 3s (kernel) + 1min 2.5s (userspace) = 1min 5.5s"),
            Some(65.5)
        );
        assert_eq!(
            p("Startup finished in 1.2s (kernel) + 800ms (userspace) = 2s 0ms"),
            Some(2.0)
        );
        assert_eq!(p(""), None);
    }
}
