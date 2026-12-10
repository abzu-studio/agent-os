//! The GPU, detected from sysfs: NVIDIA through NVML (libnvidia-ml, which the
//! driver ships, loaded at run time) and AMD through amdgpu's sysfs files.
//! Other GPUs report nothing and the card is left out.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fs::read_to_string;
use std::path::PathBuf;

#[derive(Default)]
pub struct Gpu {
    pub name: String,
    pub util: f32,
    pub vram: (u64, u64),
    pub temp: Option<f32>,
    pub watts: Option<f32>,
    /// GPU memory per process (NVIDIA): pid, bytes.
    pub procs: Vec<(i32, u64)>,
}

pub enum Src {
    Nvml(Nvml),
    Amd(PathBuf, Option<PathBuf>),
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
                        Src::Amd(dev, hw),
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
            Src::Amd(dev, hw) => {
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

type Dev = *mut c_void;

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
