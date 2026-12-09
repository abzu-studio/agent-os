//! The LADSPA ABI by hand (no bindings crate): one plugin, 12 audio inputs
//! and 12 outputs. The only unsafe code in aosmix besides the mmap.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::ptr::{copy_nonoverlapping, null};

use crate::dsp::{Block, C, Engine};
use crate::mix::{N, Shared};

type H = *mut c_void;

#[repr(C)]
struct Hint(c_int, f32, f32);

#[repr(C)]
pub struct Descriptor {
    id: c_ulong,
    label: *const c_char,
    props: c_int,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    count: c_ulong,
    ports: *const c_int,
    names: *const *const c_char,
    hints: *const Hint,
    data: *mut c_void,
    instantiate: extern "C" fn(*const Descriptor, c_ulong) -> H,
    connect: extern "C" fn(H, c_ulong, *mut f32),
    activate: Option<extern "C" fn(H)>,
    run: extern "C" fn(H, c_ulong),
    run_adding: Option<extern "C" fn(H, c_ulong)>,
    run_adding_gain: Option<extern "C" fn(H, f32)>,
    deactivate: Option<extern "C" fn(H)>,
    cleanup: extern "C" fn(H),
}

struct Sync<T>(T);
// SAFETY: only pointers to immutable static data.
unsafe impl<T> std::marker::Sync for Sync<T> {}

macro_rules! names {
    ($($n:literal)*) => { [$(concat!("In ", $n, "\0").as_ptr().cast(),)* $(concat!("Out ", $n, "\0").as_ptr().cast(),)*] };
}
static NAMES: Sync<[*const c_char; 2 * N]> = Sync(names!(1 2 3 4 5 6 7 8 9 10 11 12));
// Audio (8) input (1) / output (2).
static PORTS: [c_int; 2 * N] = {
    let mut p = [9; 2 * N];
    let mut i = N;
    while i < 2 * N {
        p[i] = 10;
        i += 1;
    }
    p
};
static HINTS: [Hint; 2 * N] = [const { Hint(0, 0.0, 0.0) }; 2 * N];
static DESC: Sync<Descriptor> = Sync(Descriptor {
    id: 0x0041_4f53,
    label: c"aosmix".as_ptr(),
    props: 4 | 2, // hard-RT capable; in-place broken (outputs are written while inputs are read)
    name: c"Agent OS mixer engine".as_ptr(),
    maker: c"Agent OS".as_ptr(),
    copyright: c"MIT".as_ptr(),
    count: 2 * N as c_ulong,
    ports: PORTS.as_ptr(),
    names: NAMES.0.as_ptr(),
    hints: HINTS.as_ptr(),
    data: std::ptr::null_mut(),
    instantiate,
    connect,
    activate: None,
    run,
    run_adding: None,
    run_adding_gain: None,
    deactivate: None,
    cleanup,
});

struct Inst {
    port: [*mut f32; 2 * N],
    s: &'static Shared,
    e: Engine,
}

#[unsafe(no_mangle)]
pub extern "C" fn ladspa_descriptor(i: c_ulong) -> *const Descriptor {
    if i == 0 { &DESC.0 } else { null() }
}

extern "C" fn instantiate(_: *const Descriptor, sr: c_ulong) -> H {
    match Shared::open() {
        Ok(s) => Box::into_raw(Box::new(Inst {
            port: [std::ptr::null_mut(); 2 * N],
            s,
            e: Engine::new(sr as f32),
        }))
        .cast(),
        Err(e) => {
            eprintln!("aosmix: no shared state: {e}");
            std::ptr::null_mut()
        }
    }
}

extern "C" fn connect(h: H, port: c_ulong, p: *mut f32) {
    // SAFETY: h came from instantiate and the host does not share it across threads.
    if let Some(i) = unsafe { h.cast::<Inst>().as_mut() } {
        i.port[port as usize % (2 * N)] = p;
    }
}

extern "C" fn run(h: H, n: c_ulong) {
    // SAFETY: as in connect; every connected port holds at least n samples.
    // Samples are copied through raw pointers, so ports the host aliases
    // (shared silence and scratch buffers) never become Rust references.
    let Some(i) = (unsafe { h.cast::<Inst>().as_mut() }) else {
        return;
    };
    let (mut inp, mut out): (Block, Block) = ([[0.0; C]; N], [[0.0; C]; N]);
    let mut at = 0;
    while at < n as usize {
        let len = C.min(n as usize - at);
        for (b, &p) in inp.iter_mut().zip(&i.port[..N]) {
            if !p.is_null() {
                unsafe { copy_nonoverlapping(p.add(at), b.as_mut_ptr(), len) };
                b[len..].fill(0.0);
            }
        }
        i.e.run(i.s, &inp, &mut out);
        for (b, &p) in out.iter().zip(&i.port[N..]) {
            if !p.is_null() {
                unsafe { copy_nonoverlapping(b.as_ptr(), p.add(at), len) };
            }
        }
        at += len;
    }
}

extern "C" fn cleanup(h: H) {
    if !h.is_null() {
        // SAFETY: h came from Box::into_raw in instantiate and is freed once.
        drop(unsafe { Box::from_raw(h.cast::<Inst>()) });
    }
}
