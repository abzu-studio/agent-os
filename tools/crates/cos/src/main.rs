//! `cos`: the Claude OS command line.
//!
//! Starts as a tiny, dependency-free status tool that reads `/proc` directly.
//! Grow it with subcommands; keep it allocation-light and dependency-free
//! where possible.

use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        None | Some("status") => status(),
        Some("-V" | "--version" | "version") => {
            println!("cos {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => {
            eprintln!("cos: unknown command '{other}'\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cos: {e}");
            ExitCode::FAILURE
        }
    }
}

const HELP: &str = "\
usage: cos [command]

commands:
  status    kernel, uptime, load and memory (default)
  version   print version
  help      print this help
";

fn status() -> io::Result<()> {
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")?;
    let uptime = fs::read_to_string("/proc/uptime")?;
    let loadavg = fs::read_to_string("/proc/loadavg")?;
    let meminfo = fs::read_to_string("/proc/meminfo")?;

    let up_secs = uptime
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    let load: Vec<&str> = loadavg.split_whitespace().take(3).collect();
    let total = meminfo_kib(&meminfo, "MemTotal:");
    let avail = meminfo_kib(&meminfo, "MemAvailable:");
    let used = total.saturating_sub(avail);

    let mut out = io::stdout().lock();
    writeln!(out, "kernel  {}", kernel.trim())?;
    writeln!(out, "uptime  {}", fmt_duration(up_secs))?;
    writeln!(out, "load    {}", load.join(" "))?;
    writeln!(
        out,
        "memory  {} / {} MiB ({}%)",
        used / 1024,
        total / 1024,
        (used * 100).checked_div(total).unwrap_or(0)
    )?;
    Ok(())
}

/// Value in KiB for a `/proc/meminfo` key, or 0 if missing.
fn meminfo_kib(meminfo: &str, key: &str) -> u64 {
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn fmt_duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3_600, secs % 3_600 / 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meminfo() {
        let s = "MemTotal:       16000000 kB\nMemAvailable:    8000000 kB\n";
        assert_eq!(meminfo_kib(s, "MemTotal:"), 16_000_000);
        assert_eq!(meminfo_kib(s, "MemAvailable:"), 8_000_000);
        assert_eq!(meminfo_kib(s, "Nope:"), 0);
    }

    #[test]
    fn formats_duration() {
        assert_eq!(fmt_duration(59), "0m");
        assert_eq!(fmt_duration(3_660), "1h 1m");
        assert_eq!(fmt_duration(90_061), "1d 1h 1m");
    }
}
