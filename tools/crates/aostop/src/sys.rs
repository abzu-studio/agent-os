//! CPU, memory and processes from /proc, sampled only while the window shows.
//! One read of /proc/stat and /proc/meminfo, and one of /proc/<pid>/stat per
//! process; a process's full name (its cmdline) is read once, when it appears,
//! and so is whether it is an AI agent (the shared registry, `aosagent`). An
//! agent's whole process tree (its tools, shells, MCP servers) counts as agent.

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
    /// An AI agent, or started by one.
    pub agent: bool,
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

#[derive(Default)]
pub struct Sys {
    pub cpu: f32,
    pub cores: Vec<f32>,
    /// CPU package temperature, °C, where a sensor driver reports it.
    pub temp: Option<f32>,
    pub mem: (u64, u64),
    pub swap: (u64, u64),
    pub uptime: u64,
    /// Seconds from power-on to the end of system startup (firmware included).
    pub boot: Option<f32>,
    /// CPU (and DRAM, or the whole platform) power, watts, from RAPL.
    pub watts: Option<f32>,
    /// Load average over the last minute.
    pub load: f32,
    pub cpu_hist: Hist,
    pub mem_hist: Hist,
    /// The agents' share of the CPU (0..1) and their resident memory, bytes.
    pub agent: (f32, u64),
    pub agent_cpu: Hist,
    pub agent_mem: Hist,
    pub procs: Vec<Proc>,
    /// Per CPU line of /proc/stat: (busy, total) jiffies at the last sample.
    last: Vec<(u64, u64)>,
    /// pid -> (cpu jiffies, name, is an agent itself) at the last sample.
    seen: HashMap<i32, (u64, String, bool)>,
    sensor: Option<String>,
    pub rapl: Vec<Zone>,
    page: u64,
}

impl Sys {
    pub fn new() -> Self {
        // rapl() first: it gives up group power before anything is spawned.
        let rapl = rapl();
        Sys {
            sensor: cpu_sensor(),
            rapl,
            boot: boot(),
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
        let w: Vec<f32> = self.rapl.iter_mut().filter_map(Zone::watts).collect();
        self.watts = (!w.is_empty()).then(|| w.iter().sum());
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
        // Each process's parent and whether it is an agent itself, for the trees.
        let mut tree = Vec::with_capacity(self.procs.len());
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
            let (t0, name, own) = match self.seen.remove(&pid) {
                Some((t, n, a)) => (t.min(ticks), n, a),
                None => {
                    let (n, a) = name(pid, head);
                    (if first { ticks } else { 0 }, n, a)
                }
            };
            self.procs.push(Proc {
                pid,
                cpu: (ticks - t0) as f32 / span,
                mem: rss * self.page,
                gpu: 0,
                name: name.clone(),
                agent: own,
            });
            tree.push((num(1) as i32, own));
            seen.insert(pid, (ticks, name, own));
        }
        self.seen = seen;
        self.agents(&tree);
        if !first {
            self.agent_cpu.push(self.agent.0);
            self.agent_mem
                .push(self.agent.1 as f32 / self.mem.1.max(1) as f32);
        }
    }

    /// Mark every process an agent started (at any depth), then sum the agents.
    fn agents(&mut self, tree: &[(i32, bool)]) {
        let at: HashMap<i32, usize> = self
            .procs
            .iter()
            .enumerate()
            .map(|(i, p)| (p.pid, i))
            .collect();
        // 0 unknown, 1 not an agent's, 2 an agent's: each chain is walked once.
        let mut k: Vec<u8> = tree.iter().map(|t| if t.1 { 2 } else { 0 }).collect();
        let mut chain = Vec::new();
        for i in 0..k.len() {
            let mut j = i;
            while k[j] == 0 && chain.len() < 64 {
                chain.push(j);
                match at.get(&tree[j].0) {
                    Some(&p) => j = p,
                    None => break,
                }
            }
            let v = if k[j] == 2 { 2 } else { 1 };
            for c in chain.drain(..) {
                k[c] = v;
            }
        }
        self.agent = (0.0, 0);
        for (p, k) in self.procs.iter_mut().zip(k) {
            p.agent = k == 2;
            if p.agent {
                self.agent.0 += p.cpu;
                self.agent.1 += p.mem;
            }
        }
    }
}

/// A process's name: its executable's file name from the command line (comm
/// is cut to 15 characters, and Wine names it after the main thread, such as
/// "GameThread"), or comm for processes that rewrote their command line.
/// And whether it is an AI agent: its name, or the script an interpreter
/// runs (`node …/gemini`), is in the agent registry.
fn name(pid: i32, head: &str) -> (String, bool) {
    let comm = head.split_once('(').map_or("", |c| c.1);
    let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let mut args = cmd.split(|&b| b == 0).map(String::from_utf8_lossy);
    let file = |a: &str| -> String {
        let b = a.rsplit(['/', '\\']).next().unwrap_or("");
        b.trim_end_matches(".exe").into()
    };
    let base = file(&args.next().unwrap_or_default());
    let base = if base.is_empty() || base.contains(' ') || base.starts_with('-') {
        comm.into()
    } else {
        base
    };
    let script = args.next().map(|a| file(&a));
    let agent = aosagent::of(&base, script.as_deref()).is_some();
    (base, agent)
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
