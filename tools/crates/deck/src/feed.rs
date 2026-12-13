//! Tabs whose desktop program answers on its `--feed`: lines in, JSON lines out,
//! a child of deck only while the tab is open (lattice). The page's commands go
//! through as lines; the first line the program writes (its starting state) is kept
//! for clients that join later.

use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::process::{Child, Command, Stdio};

struct Feed {
    child: Child,
    buf: Vec<u8>,
    first: Option<Vec<u8>>,
}

pub fn open(bin: &str) -> io::Result<Box<dyn crate::Module>> {
    let local =
        std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/bin").join(bin));
    let child = Command::new(local.filter(|b| b.exists()).unwrap_or(bin.into()))
        .arg("--feed")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let out = child.stdout.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
    rustix::io::ioctl_fionbio(out.as_fd(), true)?;
    Ok(Box::new(Feed {
        child,
        buf: Vec::new(),
        first: None,
    }))
}

impl crate::Module for Feed {
    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.first.iter().cloned().collect()
    }

    fn msg(&mut self, m: &[u8]) {
        if let Some(i) = self
            .child
            .stdin
            .as_mut()
            .filter(|_| !m.is_empty() && !m.contains(&b'\n'))
        {
            let _ = i.write_all(&[m, b"\n"].concat());
        }
    }

    fn tick(&mut self, out: &mut Vec<Vec<u8>>) {
        let mut b = [0; 65536];
        while let Some(Ok(n @ 1..)) = self.child.stdout.as_mut().map(|s| s.read(&mut b)) {
            self.buf.extend_from_slice(&b[..n]);
        }
        while let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
            let mut l: Vec<u8> = self.buf.drain(..=i).collect();
            l.pop();
            self.first.get_or_insert_with(|| l.clone());
            out.push(l);
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
