//! CPU, memory and processes, sampled only while something shows them. The
//! counters come from the system (`linux`: /proc and sysfs; `macos`: Mach,
//! libproc and sysctl); the rest is shared. A process's full name (its command
//! line) is read once, when it appears, and so is whether it is an AI agent
//! (the shared registry, `aosagent`). An agent's whole process tree (its tools,
//! shells, MCP servers) counts as agent.

use std::collections::HashMap;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(target_os = "linux")]
pub use linux::Zone;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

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
    #[cfg(target_os = "linux")]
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
    /// pid -> (CPU time, name, is an agent itself) at the last sample.
    seen: HashMap<i32, (u64, String, bool)>,
    #[cfg(target_os = "linux")]
    pub rapl: Vec<Zone>,
    os: os::Os,
}

/// One process as the system reports it: CPU time in the unit `os::stats`
/// measures the whole CPU in, resident memory in bytes.
pub struct Raw<'a> {
    pid: i32,
    ppid: i32,
    ticks: u64,
    rss: u64,
    /// The kernel's short name, for processes without a usable command line.
    comm: &'a str,
}

impl Sys {
    pub fn new() -> Self {
        let mut s = Sys::default();
        os::init(&mut s);
        s
    }

    pub fn sample(&mut self) {
        // The CPU time the whole machine had since the last sample; None the first time.
        let span = os::stats(self);
        let first = span.is_none();
        let span = span.unwrap_or(1.0);
        if !first {
            self.cpu_hist.push(self.cpu);
            self.mem_hist
                .push(self.mem.0 as f32 / self.mem.1.max(1) as f32);
        }

        let mut old = std::mem::take(&mut self.seen);
        let mut seen = HashMap::with_capacity(old.len());
        // Each process's parent and whether it is an agent itself, for the trees.
        let mut tree = Vec::with_capacity(self.procs.len());
        let mut procs = std::mem::take(&mut self.procs);
        procs.clear();
        os::each(&self.os, |r| {
            if r.rss == 0 {
                return; // kernel threads and zombies
            }
            let (t0, name, own) = match old.remove(&r.pid) {
                Some((t, n, a)) => (t.min(r.ticks), n, a),
                None => {
                    let (n, a) = name(r.pid, r.comm);
                    (if first { r.ticks } else { 0 }, n, a)
                }
            };
            procs.push(Proc {
                pid: r.pid,
                cpu: (r.ticks - t0) as f32 / span,
                mem: r.rss,
                gpu: 0,
                name: name.clone(),
                agent: own,
            });
            tree.push((r.ppid, own));
            seen.insert(r.pid, (r.ticks, name, own));
        });
        (self.procs, self.seen) = (procs, seen);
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
/// is cut to 15 or 16 characters, and Wine names it after the main thread, such as
/// "GameThread"), or comm for processes that rewrote their command line.
/// And whether it is an AI agent: its name, or the script an interpreter
/// runs (`node …/gemini`), is in the agent registry.
fn name(pid: i32, comm: &str) -> (String, bool) {
    let cmd = os::cmdline(pid);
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
