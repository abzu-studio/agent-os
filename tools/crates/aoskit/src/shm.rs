//! A shared-memory pool that gives its memory back while the surface is still.
//!
//! A window's pixels live twice while it is open: in the client's shm pool and in
//! the compositor's texture. Once the compositor has uploaded a frame and let go
//! of its buffer, the pool is only needed for the next frame, so [`Pool`] frees it
//! after [`TRIM`] without a new frame and makes it again on the next one (one
//! memfd and mmap, well under a millisecond). An open panel or the wallpaper then
//! costs its texture only, not also its full-size buffers.

use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::client::protocol::wl_shm::Format;
use smithay_client_toolkit::shm::{
    Shm,
    slot::{Buffer, SlotPool},
};

/// How long a surface stays still before its pool is freed.
pub const TRIM: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Pool {
    pool: Option<SlotPool>,
    /// The frame on screen, kept to learn when the compositor lets it go.
    last: Option<Buffer>,
    /// When the last frame went out; `None` once there is nothing to free.
    at: Option<Instant>,
}

impl Pool {
    /// A `w`×`h` buffer (4 bytes a pixel) and its pixels, from a pool made again if
    /// it was freed. Hand the buffer back with [`Pool::shown`] once it is attached.
    pub fn buffer(
        &mut self,
        shm: &Shm,
        w: i32,
        h: i32,
        format: Format,
    ) -> Result<(Buffer, &mut [u8]), Box<dyn std::error::Error>> {
        self.at = None;
        let pool = match &mut self.pool {
            Some(p) => p,
            p => p.insert(SlotPool::new((w * h * 4) as usize, shm)?),
        };
        Ok(pool.create_buffer(w, h, w * 4, format)?)
    }

    /// The buffer was attached and committed: free the pool once it is let go.
    pub fn shown(&mut self, b: Buffer) {
        self.last = Some(b);
        self.at = Some(Instant::now());
    }

    /// Time until [`Pool::trim`] is due, for a poll(2) timeout; `None` if nothing waits.
    pub fn due(&self) -> Option<Duration> {
        self.at.map(|t| TRIM.saturating_sub(t.elapsed()))
    }

    /// [`Pool::due`] as a poll(2) timeout, the sooner of it and `other`.
    pub fn wait(&self, other: Option<Duration>) -> Option<rustix::event::Timespec> {
        let d = match (self.due(), other) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }?;
        Some(rustix::event::Timespec {
            tv_sec: d.as_secs() as _,
            tv_nsec: d.subsec_nanos() as _,
        })
    }

    /// Free the pool if the surface has been still for [`TRIM`] and the compositor
    /// has let go of the last frame; if it still holds it, try again later.
    pub fn trim(&mut self) {
        let (Some(t), Some(p), Some(b)) = (self.at, &mut self.pool, &self.last) else {
            return;
        };
        if t.elapsed() < TRIM {
            return;
        }
        if b.canvas(p).is_none() {
            self.at = Some(Instant::now());
            return;
        }
        (self.last, self.pool, self.at) = (None, None, None);
    }
}
