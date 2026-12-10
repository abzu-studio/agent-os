//! Sound: the output and microphone, which are the mixer's own device picks
//! (A1, the bus every app plays through, and Mic), so Settings and the mixer
//! always agree.

use aosmix::pa::{self, Conn, Model, Pick, Set};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// The mixer's device slots shown here: output (A1) and microphone (Mic).
pub const OUT: usize = 3;
pub const MIC: usize = 0;

pub struct Sound {
    c: Conn,
    pub m: Model,
}

impl Sound {
    /// None when the sound server is not running.
    pub fn open(name: &str) -> Option<Self> {
        let mut c = Conn::watch(name).ok()?;
        let m = Model::load(&mut c).ok()?;
        Some(Sound { c, m })
    }

    pub fn fd(&self) -> &std::os::unix::net::UnixStream {
        self.c.fd()
    }

    /// Read what the server sent: whether the devices changed; None if it went away.
    pub fn pump(&mut self) -> Option<bool> {
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        while self.c.buffered()
            || poll(&mut [PollFd::new(self.c.fd(), PollFlags::IN)], Some(&now)).is_ok_and(|n| n > 0)
        {
            self.c.packet().ok()?;
        }
        if !self.c.changed {
            return Some(false);
        }
        let old = (self.m.outs.clone(), self.m.ins.clone(), self.m.pick.clone());
        self.m = Model::load(&mut self.c).ok()?;
        Some(old != (self.m.outs.clone(), self.m.ins.clone(), self.m.pick.clone()))
    }

    /// Slot `d`'s choices and the index of the one in use.
    pub fn choices(&self, d: usize) -> (Vec<String>, usize) {
        let c = self.m.choices(d);
        let on = c.iter().position(|x| x.0 == self.m.pick[d]).unwrap_or(0);
        (c.into_iter().map(|x| x.1).collect(), on)
    }

    pub fn pick(&mut self, d: usize, i: usize) -> Result<(), String> {
        let p: Pick = self.m.choices(d).get(i).ok_or("no such device")?.0.clone();
        pa::apply(&mut self.c, &self.m, Set::Device(d, p)).map_err(|e| e.to_string())?;
        self.m.pick = pa::picks();
        Ok(())
    }
}
