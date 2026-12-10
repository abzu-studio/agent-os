//! The task tab: aostop's numbers, from `aostop --feed` (one JSON line a
//! second) run only while the tab is open, so the counters keep aostop's
//! setgid access to RAPL and nothing samples while the companion app is elsewhere.
//!
//! To the page: aostop's JSON lines as they come. From the page: `[0, pid
//! u32]` end a process (SIGTERM), `[1, pid u32]` kill it (SIGKILL).

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::process::{Child, Command, Stdio};

use rustix::process::{Pid, Signal, kill_process};

struct Task {
    feed: Child,
    buf: Vec<u8>,
    last: Vec<u8>,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    let bin = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/bin/aostop"));
    let feed = Command::new(bin.filter(|b| b.exists()).unwrap_or("aostop".into()))
        .arg("--feed")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    rustix::io::ioctl_fionbio(
        feed.stdout
            .as_ref()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .as_fd(),
        true,
    )?;
    Ok(Box::new(Task {
        feed,
        buf: Vec::new(),
        last: Vec::new(),
    }))
}

impl crate::Module for Task {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        [self.last.clone()]
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect()
    }

    fn msg(&mut self, m: &[u8]) {
        if let [op @ (0 | 1), a, b, c, d] = *m
            // A real process only: kill(-1) would signal every process of the user.
            && let pid @ 2.. = i32::from_le_bytes([a, b, c, d])
            && let Some(pid) = Pid::from_raw(pid)
        {
            let _ = kill_process(pid, if op == 0 { Signal::TERM } else { Signal::KILL });
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let mut b = [0; 65536];
        while let Some(Ok(n @ 1..)) = self.feed.stdout.as_mut().map(|s| s.read(&mut b)) {
            self.buf.extend_from_slice(&b[..n]);
        }
        while let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
            self.last = self.buf.drain(..=i).collect();
            self.last.pop();
            out.push(self.last.clone());
        }
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        let _ = self.feed.kill();
        let _ = self.feed.wait();
    }
}
