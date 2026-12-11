//! The counters on macOS: Mach for the CPUs and memory, libproc for the
//! processes, sysctl for the rest. Without root, libproc reports only the
//! user's own processes (the agents among them); the totals are the whole
//! machine's. There is no temperature, power or boot time without root.
#![allow(unsafe_code)]

use super::{Raw, Sys};
use std::ffi::{CStr, c_int, c_void};
use std::mem::{MaybeUninit, size_of};
use std::time::Instant;

// The Mach calls libc marks deprecated (it points at the mach2 crate),
// declared here rather than adding a crate for three symbols.
#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}
unsafe extern "C" {
    fn mach_timebase_info(t: *mut Timebase) -> c_int;
    fn mach_host_self() -> libc::mach_port_t;
    static mach_task_self_: libc::mach_port_t;
}

#[derive(Default)]
pub struct Os {
    /// Per CPU: (busy, total) ticks at the last sample.
    last: Vec<(u64, u64)>,
    at: Option<Instant>,
    /// Mach time to nanoseconds (libproc's CPU times are Mach time on Apple silicon).
    numer: u64,
    denom: u64,
    page: u64,
}

pub fn init(s: &mut Sys) {
    let mut tb = Timebase { numer: 1, denom: 1 };
    // SAFETY: fills the struct it is given.
    unsafe { mach_timebase_info(&mut tb) };
    s.os = Os {
        numer: tb.numer.max(1) as u64,
        denom: tb.denom.max(1) as u64,
        // SAFETY: no arguments.
        page: unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64,
        ..Default::default()
    };
}

/// A sysctl value by name, as a plain struct or number.
fn sysctl<T: Copy>(name: &CStr) -> Option<T> {
    let mut v = MaybeUninit::<T>::uninit();
    let mut n = size_of::<T>();
    // SAFETY: the kernel writes at most n bytes into v and says how many.
    let r = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            v.as_mut_ptr().cast(),
            &mut n,
            std::ptr::null_mut(),
            0,
        )
    };
    // SAFETY: a full-size answer initialised it.
    (r == 0 && n == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

/// Per CPU (busy, total) ticks since boot.
fn cores() -> Vec<(u64, u64)> {
    let (mut n, mut info, mut count) = (0, std::ptr::null_mut(), 0);
    // SAFETY: Mach allocates the array and says its size; it is freed below.
    let r = unsafe {
        libc::host_processor_info(
            mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut n,
            &mut info,
            &mut count,
        )
    };
    if r != 0 || info.is_null() {
        return Vec::new();
    }
    // SAFETY: n CPUs of CPU_STATE_MAX tick counters each, as Mach reported.
    let t = unsafe { std::slice::from_raw_parts(info as *const u32, count as usize) };
    let v = t
        .as_chunks::<{ libc::CPU_STATE_MAX as usize }>()
        .0
        .iter()
        .take(n as usize)
        .map(|c| {
            let idle = c[libc::CPU_STATE_IDLE as usize] as u64;
            let total = c.iter().map(|&x| x as u64).sum::<u64>();
            (total - idle, total)
        })
        .collect();
    // SAFETY: the region Mach allocated above, in bytes.
    unsafe {
        libc::vm_deallocate(
            mach_task_self_,
            info as libc::vm_address_t,
            count as usize * size_of::<c_int>(),
        )
    };
    v
}

/// The whole machine's numbers. Returns the nanoseconds the whole CPU ran
/// since the last sample (wall time × CPUs), the unit of `Raw::ticks`; None on
/// the first.
pub fn stats(s: &mut Sys) -> Option<f32> {
    let now = cores();
    let first = s.os.last.len() != now.len();
    let prev = if first {
        now.clone()
    } else {
        std::mem::take(&mut s.os.last)
    };
    let load = |(b, t): (u64, u64), (b0, t0): (u64, u64)| {
        b.saturating_sub(b0) as f32 / t.saturating_sub(t0).max(1) as f32
    };
    let sum = |v: &[(u64, u64)]| v.iter().fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1));
    s.cpu = load(sum(&now), sum(&prev));
    s.cores = now.iter().zip(&prev).map(|(a, b)| load(*a, *b)).collect();
    let span = s.os.at.map_or(1.0, |t| t.elapsed().as_nanos() as f32) * now.len().max(1) as f32;
    (s.os.last, s.os.at) = (now, Some(Instant::now()));

    // Used as Activity Monitor counts it: app memory, wired and compressed.
    let total: u64 = sysctl(c"hw.memsize").unwrap_or(0);
    // SAFETY: zeroed is a valid vm_statistics64 (plain counters).
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut n = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: Mach fills at most n integers of vm.
    let r = unsafe {
        libc::host_statistics64(
            mach_host_self(),
            libc::HOST_VM_INFO64,
            (&raw mut vm).cast(),
            &mut n,
        )
    };
    if r == 0 {
        let pages = (vm.internal_page_count as u64).saturating_sub(vm.purgeable_count as u64)
            + vm.wire_count as u64
            + vm.compressor_page_count as u64;
        s.mem = ((pages * s.os.page).min(total), total);
    }
    if let Some(x) = sysctl::<libc::xsw_usage>(c"vm.swapusage") {
        s.swap = (x.xsu_used, x.xsu_total);
    }
    let mut l = [0.0f64; 3];
    // SAFETY: room for the one average asked for.
    if unsafe { libc::getloadavg(l.as_mut_ptr(), 1) } == 1 {
        s.load = l[0] as f32;
    }
    if let Some(b) = sysctl::<libc::timeval>(c"kern.boottime") {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        s.uptime = now.map_or(0, |d| d.as_secs().saturating_sub(b.tv_sec as u64));
    }
    (!first).then_some(span)
}

/// Every process libproc lets this user read.
pub fn each(os: &Os, mut f: impl FnMut(Raw)) {
    // SAFETY: a null buffer asks for the count only.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0 as c_int; n.max(0) as usize + 64];
    let bytes = (pids.len() * size_of::<c_int>()) as c_int;
    // SAFETY: the buffer holds `bytes`; libproc returns how many pids it wrote.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(n.max(0) as usize);
    let want = size_of::<libc::proc_taskallinfo>() as c_int;
    for pid in pids.into_iter().filter(|&p| p > 0) {
        let mut i = MaybeUninit::<libc::proc_taskallinfo>::uninit();
        // SAFETY: libproc writes at most `want` bytes and returns how many.
        let r = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTASKALLINFO,
                0,
                i.as_mut_ptr().cast::<c_void>(),
                want,
            )
        };
        if r != want {
            continue; // gone, or another user's
        }
        // SAFETY: fully written, as checked above.
        let i = unsafe { i.assume_init() };
        let (b, t) = (&i.pbsd, &i.ptinfo);
        let mach = t.pti_total_user + t.pti_total_system;
        let name = if b.pbi_name[0] != 0 {
            &b.pbi_name[..]
        } else {
            &b.pbi_comm[..]
        };
        // SAFETY: c_char and u8 have the same layout.
        let name: &[u8] = unsafe { &*(name as *const [libc::c_char] as *const [u8]) };
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        f(Raw {
            pid,
            ppid: b.pbi_ppid as i32,
            ticks: (mach as u128 * os.numer as u128 / os.denom as u128) as u64,
            rss: t.pti_resident_size,
            comm: std::str::from_utf8(&name[..end]).unwrap_or(""),
        });
    }
}

/// The command line, its arguments separated by NULs (KERN_PROCARGS2: argc,
/// the executable's path, padding, then the arguments and the environment).
pub fn cmdline(pid: i32) -> Vec<u8> {
    let mut size: usize = sysctl::<c_int>(c"kern.argmax").unwrap_or(1 << 18) as usize;
    let mut buf = vec![0u8; size];
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: the kernel writes at most `size` bytes and says how many.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || size < 4 {
        return Vec::new();
    }
    buf.truncate(size);
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let rest = &buf[4..];
    let path = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
    let rest = &rest[path..];
    let start = rest.iter().position(|&c| c != 0).unwrap_or(rest.len());
    let rest = &rest[start..];
    // The arguments end at the argc-th NUL; the environment follows.
    let end = rest
        .iter()
        .enumerate()
        .filter(|c| *c.1 == 0)
        .nth(argc.saturating_sub(1))
        .map_or(rest.len(), |c| c.0);
    rest[..end].to_vec()
}
