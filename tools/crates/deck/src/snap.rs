//! The snapshots tab: the system snapshots scripts/snapshots keeps (snapper's
//! "root" config), each one a "Snapshots" entry in the Limine boot menu.
//!
//! To the page: `snapper --jsonout list` as is, on open, every 30 s and after a
//! new snapshot; `{"error":..}` when snapper can't answer. From the page: `[0]`
//! take a snapshot now. snapper asks snapperd over D-Bus, which allows the
//! wheel group (`ALLOW_GROUPS`); snapperd itself exits when idle.

use std::io;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Snap {
    taking: Option<Child>,
    next: Instant,
}

pub fn open() -> io::Result<Box<dyn crate::Module>> {
    Ok(Box::new(Snap {
        taking: None,
        next: Instant::now(),
    }))
}

fn snapper(args: &[&str]) -> Command {
    let mut c = Command::new("snapper");
    c.args(["-c", "root"]).args(args).stdin(Stdio::null());
    c
}

fn list() -> Vec<u8> {
    match snapper(&["--jsonout", "list", "--disable-used-space"]).output() {
        Ok(o) if o.status.success() => o.stdout,
        Ok(o) => format!(
            r#"{{"error":{}}}"#,
            crate::js(String::from_utf8_lossy(&o.stderr).trim())
        )
        .into_bytes(),
        Err(_) => {
            br#"{"error":"Snapshots are off. Turn them on with scripts/snapshots."}"#.to_vec()
        }
    }
}

impl crate::Module for Snap {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.next = Instant::now() + Duration::from_secs(30);
        vec![list()]
    }

    fn msg(&mut self, m: &[u8]) {
        if m == [0] && self.taking.is_none() {
            self.taking = snapper(&["create", "-c", "number", "-d", "Companion app"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok();
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        if let Some(c) = &mut self.taking
            && !matches!(c.try_wait(), Ok(None))
        {
            self.taking = None;
            self.next = Instant::now();
        }
        if self.next <= Instant::now() {
            out.extend(self.hello());
        }
    }
}

impl Drop for Snap {
    fn drop(&mut self) {
        // A snapshot under way finishes on its own; only reap it.
        if let Some(mut c) = self.taking.take() {
            let _ = c.wait();
        }
    }
}
