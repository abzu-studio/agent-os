//! `aostop`: the Agent OS task manager.
//!
//! On Linux a module: a window on the shared modules workspace (Super+`)
//! (`win`). Everywhere, `--feed`: the same numbers as JSON lines, which the
//! companion app's task tab and the macOS app (`macos/`) draw.

mod gpu;
mod sys;
#[cfg(target_os = "linux")]
use aoskit::{draw, theme};
#[cfg(target_os = "linux")]
mod plot;
#[cfg(target_os = "linux")]
mod ui;
#[cfg(target_os = "linux")]
mod win;

use std::process::ExitCode;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const SAMPLE: Duration = Duration::from_secs(1);

const HELP: &str = "\
usage: aostop [--preview FILE.ppm | --feed | --version]

Agent OS task manager: CPU, memory, GPU and processes.
Click a graph to list processes by that resource (Esc goes back), a row to
select it, kill to stop it (again: kill -9).
Keys: Up/Down select, Delete ends the selected process, Esc closes.
  --preview FILE   render the view to a PPM image (no Wayland needed)
  --feed           print the numbers as one JSON line a second (aospad's task tab)
";

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    aoskit::log_panics("aostop");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        #[cfg(target_os = "linux")]
        None => win::run(),
        #[cfg(target_os = "linux")]
        Some("--preview") => win::preview(&args.next().unwrap_or_else(|| "aostop.ppm".into())),
        Some("--feed") => feed(),
        Some("-V" | "--version") => {
            println!("aostop {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            print!("{HELP}");
            Ok(())
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away (a closed feed pipe): a normal end, and stderr may be that pipe too.
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "aostop: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One sample of everything: /proc, then the GPU, its memory per process and
/// the agents' share of it.
fn sample(sys: &mut sys::Sys, gpu: &mut Option<(gpu::Src, gpu::Gpu)>) {
    sys.sample();
    if let Some((src, g)) = gpu {
        src.sample(g);
        for &(pid, b) in &g.procs {
            if let Some(p) = sys.procs.iter_mut().find(|p| p.pid == pid) {
                p.gpu = b;
            }
        }
        let pids: Vec<i32> = sys
            .procs
            .iter()
            .filter(|p| p.agent)
            .map(|p| p.pid)
            .collect();
        g.agent = if pids.is_empty() {
            0.0
        } else {
            src.busy(&pids).min(g.util)
        };
    }
}

/// The numbers aospad's task tab shows, one JSON line a second, until stdout
/// closes: no window, no font, the same counters (RAPL through the setgid
/// group, the GPU through NVML or sysfs). Processes: the top 30 by CPU, by
/// memory and by VRAM, and every agent process, as `[pid, name, cpu, mem,
/// vram, agent 0|1]`; `agent` is the agents' `[cpu, mem]`.
fn feed() -> Res<()> {
    use std::io::Write;
    let (mut sys, mut gpu) = (sys::Sys::new(), gpu::Src::detect());
    let mut out = std::io::stdout().lock();
    loop {
        sample(&mut sys, &mut gpu);
        let mut g = String::from("null");
        if let Some((_, gg)) = &gpu {
            g = format!(
                r#"{{"name":{},"util":{:.3},"agent":{:.3},"vram":[{},{}],"temp":{},"w":{}}}"#,
                js(&gg.name),
                gg.util,
                gg.agent,
                gg.vram.0,
                gg.vram.1,
                num(gg.temp),
                num(gg.watts)
            );
        }
        let gw = gpu.as_ref().and_then(|g| g.1.watts);
        let w = (sys.watts.is_some() || gw.is_some())
            .then(|| sys.watts.unwrap_or(0.0) + gw.unwrap_or(0.0));
        let p = &sys.procs;
        let mut keep = vec![false; p.len()];
        let mut o: Vec<usize> = (0..p.len()).collect();
        for k in 0..3 {
            o.sort_by(|&a, &b| match k {
                0 => p[b].cpu.total_cmp(&p[a].cpu),
                1 => p[b].mem.cmp(&p[a].mem),
                _ => p[b].gpu.cmp(&p[a].gpu),
            });
            for &i in o.iter().take(30).filter(|&&i| k < 2 || p[i].gpu > 0) {
                keep[i] = true;
            }
        }
        for (k, p) in keep.iter_mut().zip(p) {
            *k |= p.agent;
        }
        let procs: Vec<String> = (0..p.len())
            .filter(|&i| keep[i])
            .map(|i| {
                format!(
                    "[{},{},{:.4},{},{},{}]",
                    p[i].pid,
                    js(&p[i].name),
                    p[i].cpu,
                    p[i].mem,
                    p[i].gpu,
                    p[i].agent as u8
                )
            })
            .collect();
        let cores: Vec<String> = sys.cores.iter().map(|c| format!("{c:.3}")).collect();
        writeln!(
            out,
            r#"{{"cpu":{:.3},"agent":[{:.3},{}],"cores":[{}],"temp":{},"load":{:.2},"boot":{},"mem":[{},{}],"swap":[{},{}],"gpu":{g},"w":{},"p":[{}]}}"#,
            sys.cpu,
            sys.agent.0,
            sys.agent.1,
            cores.join(","),
            num(sys.temp),
            sys.load,
            num(sys.boot),
            sys.mem.0,
            sys.mem.1,
            sys.swap.0,
            sys.swap.1,
            num(w),
            procs.join(",")
        )?;
        out.flush()?;
        std::thread::sleep(SAMPLE);
    }
}

fn num(v: Option<f32>) -> String {
    v.map_or("null".into(), |v| format!("{v:.1}"))
}

/// A JSON string literal.
fn js(s: &str) -> String {
    let mut o = String::from('"');
    for ch in s.chars() {
        match ch {
            '"' | '\\' => o.extend(['\\', ch]),
            c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}
