//! The GPU, detected from sysfs: NVIDIA through NVML (libnvidia-ml, which the
//! driver ships, loaded at run time) and AMD through amdgpu's sysfs files.
//! Other GPUs report nothing and the card is left out. The agents' share of
//! the GPU: NVML's per-process utilisation, or on AMD the engine time DRM
//! reports per open file (fdinfo), read for agent processes only.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fs::read_to_string;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default)]
pub struct Gpu {
    pub name: String,
    pub util: f32,
    pub vram: (u64, u64),
    pub temp: Option<f32>,
    pub watts: Option<f32>,
    /// GPU memory per process (NVIDIA): pid, bytes.
    pub procs: Vec<(i32, u64)>,
    /// The agents' share of it (0..1).
    pub agent: f32,
}

pub enum Src {
    Nvml(Nvml),
    /// The device, its hwmon, and per DRM client (pid, client id) its gfx
    /// ns at the last agent reading, and when that was.
    Amd(PathBuf, Option<PathBuf>, HashMap<(i32, u64), u64>, Instant),
}

impl Src {
    pub fn detect() -> Option<(Src, Gpu)> {
        for e in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
            let dev = e.path().join("device");
            let n = e.file_name();
            if n.to_str()
                .is_none_or(|n| !n.starts_with("card") || n.contains('-'))
            {
                continue;
            }
            match read_to_string(dev.join("vendor"))
                .unwrap_or_default()
                .trim()
            {
                "0x10de" => {
                    if let Some(n) = Nvml::open() {
                        let name = n.name();
                        return Some((
                            Src::Nvml(n),
                            Gpu {
                                name,
                                ..Default::default()
                            },
                        ));
                    }
                }
                "0x1002" if dev.join("gpu_busy_percent").exists() => {
                    let hw = std::fs::read_dir(dev.join("hwmon"))
                        .ok()
                        .and_then(|mut d| Some(d.next()?.ok()?.path()));
                    let name = "AMD Radeon".into();
                    return Some((
                        Src::Amd(dev, hw, HashMap::new(), Instant::now()),
                        Gpu {
                            name,
                            ..Default::default()
                        },
                    ));
                }
                _ => {}
            }
        }
        None
    }

    pub fn sample(&self, g: &mut Gpu) {
        match self {
            Src::Nvml(n) => n.sample(g),
            Src::Amd(dev, hw, ..) => {
                let num = |p: PathBuf| read_to_string(p).ok()?.trim().parse::<u64>().ok();
                g.util = num(dev.join("gpu_busy_percent")).unwrap_or(0) as f32 / 100.0;
                g.vram = (
                    num(dev.join("mem_info_vram_used")).unwrap_or(0),
                    num(dev.join("mem_info_vram_total")).unwrap_or(0),
                );
                if let Some(hw) = hw {
                    g.temp = num(hw.join("temp1_input")).map(|t| t as f32 / 1000.0);
                    g.watts = num(hw.join("power1_average"))
                        .or_else(|| num(hw.join("power1_input")))
                        .map(|w| w as f32 / 1e6);
                }
            }
        }
    }
}

impl Src {
    /// The share of the GPU (0..1) `pids` used since the last call.
    pub fn busy(&mut self, pids: &[i32]) -> f32 {
        match self {
            Src::Nvml(n) => n.busy(pids),
            Src::Amd(_, _, last, at) => {
                let dt = at.elapsed().as_secs_f32();
                *at = Instant::now();
                let mut now = HashMap::new();
                let mut ns = 0;
                for &pid in pids {
                    for (k, v) in drm_clients(pid) {
                        ns += v.saturating_sub(*last.get(&(pid, k)).unwrap_or(&v));
                        now.insert((pid, k), v);
                    }
                }
                *last = now;
                (ns as f32 / 1e9 / dt.max(0.1)).min(1.0)
            }
        }
    }
}

/// A process's DRM clients (one per open render node, by client id) and the
/// graphics engine time each has used, ns. Only files on /dev/dri are read.
fn drm_clients(pid: i32) -> HashMap<u64, u64> {
    let mut out = HashMap::new();
    let fd = format!("/proc/{pid}/fd");
    for e in std::fs::read_dir(&fd).into_iter().flatten().flatten() {
        if !std::fs::read_link(e.path()).is_ok_and(|l| l.starts_with("/dev/dri/")) {
            continue;
        }
        let info = read_to_string(format!(
            "/proc/{pid}/fdinfo/{}",
            e.file_name().to_string_lossy()
        ))
        .unwrap_or_default();
        let field = |k: &str| {
            info.lines()
                .find_map(|l| l.strip_prefix(k)?.trim().split(' ').next()?.parse().ok())
        };
        if let (Some(id), Some(ns)) = (field("drm-client-id:"), field("drm-engine-gfx:")) {
            out.insert(id, ns);
        }
    }
    out
}

type Dev = *mut c_void;

/// nvmlProcessUtilizationSample_t.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UtilSample {
    pid: c_uint,
    at: u64,
    sm: c_uint,
    mem: c_uint,
    enc: c_uint,
    dec: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcInfo {
    pid: c_uint,
    mem: u64,
    gpu_instance: c_uint,
    compute_instance: c_uint,
}

/// The few NVML calls used, resolved from libnvidia-ml.so.1. All return 0 on success.
pub struct Nvml {
    dev: Dev,
    util: extern "C" fn(Dev, *mut [c_uint; 2]) -> c_int,
    mem: extern "C" fn(Dev, *mut [u64; 3]) -> c_int,
    /// nvmlDeviceGetMemoryInfo_v2 (drivers 510+): "used" without the driver's
    /// reserve, as nvidia-smi reports it.
    mem2: Option<extern "C" fn(Dev, *mut [u64; 5]) -> c_int>,
    temp: extern "C" fn(Dev, c_uint, *mut c_uint) -> c_int,
    power: extern "C" fn(Dev, *mut c_uint) -> c_int,
    procs: extern "C" fn(Dev, *mut c_uint, *mut ProcInfo) -> c_int,
    name: extern "C" fn(Dev, *mut c_char, c_uint) -> c_int,
    /// nvmlDeviceGetProcessUtilization, and the newest sample's time (µs).
    putil: Option<extern "C" fn(Dev, *mut UtilSample, *mut c_uint, u64) -> c_int>,
    seen: u64,
}

unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A symbol of `lib` as a function pointer of type `F`.
///
/// SAFETY: `F` must be the symbol's real signature.
unsafe fn sym<F: Copy>(lib: *mut c_void, s: &CStr) -> Option<F> {
    // SAFETY: a non-null symbol address, read as the function pointer it is.
    let p = unsafe { dlsym(lib, s.as_ptr()) };
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy(&p) })
}

impl Nvml {
    fn open() -> Option<Self> {
        // SAFETY: the signatures below are NVML's (nvml.h); each symbol is checked
        // for null before it is turned into a function pointer. The library stays
        // loaded for the life of the process (never dlclosed).
        unsafe {
            let lib = dlopen(c"libnvidia-ml.so.1".as_ptr(), 2 /* RTLD_NOW */);
            if lib.is_null() {
                return None;
            }
            let init: extern "C" fn() -> c_int = sym(lib, c"nvmlInit_v2")?;
            let by_index: extern "C" fn(c_uint, *mut Dev) -> c_int =
                sym(lib, c"nvmlDeviceGetHandleByIndex_v2")?;
            let mut dev = std::ptr::null_mut();
            (init() == 0 && by_index(0, &mut dev) == 0).then_some(())?;
            Some(Nvml {
                dev,
                util: sym(lib, c"nvmlDeviceGetUtilizationRates")?,
                mem: sym(lib, c"nvmlDeviceGetMemoryInfo")?,
                mem2: sym(lib, c"nvmlDeviceGetMemoryInfo_v2"),
                temp: sym(lib, c"nvmlDeviceGetTemperature")?,
                power: sym(lib, c"nvmlDeviceGetPowerUsage")?,
                procs: sym(lib, c"nvmlDeviceGetGraphicsRunningProcesses_v3")?,
                name: sym(lib, c"nvmlDeviceGetName")?,
                putil: sym(lib, c"nvmlDeviceGetProcessUtilization"),
                seen: 0,
            })
        }
    }

    fn name(&self) -> String {
        let mut b = [0 as c_char; 96];
        if (self.name)(self.dev, b.as_mut_ptr(), b.len() as c_uint) != 0 {
            return "NVIDIA".into();
        }
        // SAFETY: NVML wrote a NUL-terminated string into `b` (it was zeroed, too).
        let s = unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy();
        s.trim_start_matches("NVIDIA ")
            .trim_start_matches("GeForce ")
            .into()
    }

    /// The SM share `pids` used over the samples since the last call.
    fn busy(&mut self, pids: &[i32]) -> f32 {
        let mut list = [UtilSample::default(); 64];
        let mut n = list.len() as c_uint;
        let Some(f) = self.putil else { return 0.0 };
        if f(self.dev, list.as_mut_ptr(), &mut n, self.seen) != 0 {
            return 0.0; // NVML_ERROR_NOT_FOUND: no new samples
        }
        let l = &list[..n as usize];
        self.seen = l.iter().map(|s| s.at).max().unwrap_or(self.seen);
        // A process may have several samples: its newest counts.
        let sm: u32 = l
            .iter()
            .filter(|s| {
                pids.contains(&(s.pid as i32)) && !l.iter().any(|o| o.pid == s.pid && o.at > s.at)
            })
            .map(|s| s.sm)
            .sum();
        (sm as f32 / 100.0).min(1.0)
    }

    fn sample(&self, g: &mut Gpu) {
        let (mut u, mut m, mut t, mut w) = ([0; 2], [0; 3], 0, 0);
        if (self.util)(self.dev, &mut u) == 0 {
            g.util = u[0] as f32 / 100.0;
        }
        // nvmlMemory_v2_t: version (sizeof | 2 << 24), total, reserved, free, used.
        let mut m2 = [40 | 2 << 24, 0, 0, 0, 0];
        if self.mem2.is_some_and(|f| f(self.dev, &mut m2) == 0) {
            g.vram = (m2[4], m2[1]);
        } else if (self.mem)(self.dev, &mut m) == 0 {
            g.vram = (m[2], m[0]);
        }
        g.temp = ((self.temp)(self.dev, 0, &mut t) == 0).then_some(t as f32);
        g.watts = ((self.power)(self.dev, &mut w) == 0).then_some(w as f32 / 1000.0);
        let mut list = [ProcInfo::default(); 64];
        let mut n = list.len() as c_uint;
        g.procs.clear();
        if (self.procs)(self.dev, &mut n, list.as_mut_ptr()) == 0 {
            // usedGpuMemory is u64::MAX when the driver can't tell (NVML_VALUE_NOT_AVAILABLE).
            g.procs.extend(
                list[..n as usize]
                    .iter()
                    .filter(|p| p.mem != u64::MAX)
                    .map(|p| (p.pid as i32, p.mem)),
            );
        }
    }
}
