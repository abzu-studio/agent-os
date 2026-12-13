//! The GPU. On Linux (`linux`) detected from sysfs: NVIDIA through NVML and
//! AMD through amdgpu. Elsewhere none is read yet, and the card is left out.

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

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Src;

#[cfg(not(target_os = "linux"))]
pub enum Src {}

#[cfg(not(target_os = "linux"))]
impl Src {
    pub fn detect() -> Option<(Src, Gpu)> {
        None
    }
    pub fn sample(&self, _: &mut Gpu) {
        match *self {}
    }
    pub fn busy(&mut self, _: &[i32]) -> f32 {
        match *self {}
    }
}
