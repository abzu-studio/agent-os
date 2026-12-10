//! The `claude` process: Claude Code in its SDK mode (stream-json in and
//! out, permission prompts over stdio). One process is one session.

use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

pub struct Claude {
    child: Child,
    stdin: ChildStdin,
    out: ChildStdout,
    err: ChildStderr,
    buf: Vec<u8>,
    pub stderr: String,
    next: u64,
    /// Control requests in flight: id and what they were.
    pub pending: Vec<(String, &'static str)>,
}

pub fn nonblock(fd: BorrowedFd) {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    if let Ok(f) = fcntl_getfl(fd) {
        let _ = fcntl_setfl(fd, f | OFlags::NONBLOCK);
    }
}

impl Claude {
    pub fn spawn(cwd: &str, resume: Option<&str>, model: &str, effort: &str, mode: &str, extra: &[String]) -> std::io::Result<Self> {
        let mut c = Command::new("claude");
        c.args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
        ]);
        if let Some(id) = resume {
            c.args(["--resume", id]);
        }
        if !model.is_empty() {
            c.args(["--model", model]);
        }
        if !effort.is_empty() {
            c.args(["--effort", effort]);
        }
        if !mode.is_empty() {
            c.args(["--permission-mode", mode]);
        }
        c.args(extra);
        // It dies with the window, even when the window is killed.
        // SAFETY: prctl(PR_SET_PDEATHSIG) is async-signal-safe and allocates nothing.
        #[allow(unsafe_code)]
        unsafe {
            use std::os::unix::process::CommandExt;
            c.pre_exec(|| Ok(rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::TERM))?));
        }
        // An app launched by Claude Desktop inherits its updater switch-off.
        c.env_remove("DISABLE_AUTOUPDATER")
            .env_remove("CLAUDE_CODE_AUTOUPDATER_DISABLED_BY_HOST")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn()?;
        let (stdin, out, err) = (
            child.stdin.take().unwrap(),
            child.stdout.take().unwrap(),
            child.stderr.take().unwrap(),
        );
        nonblock(out.as_fd());
        nonblock(err.as_fd());
        let mut me = Claude {
            child,
            stdin,
            out,
            err,
            buf: Vec::new(),
            stderr: String::new(),
            next: 0,
            pending: Vec::new(),
        };
        me.control("initialize", json!({}));
        Ok(me)
    }

    pub fn fds(&self) -> (&ChildStdout, &ChildStderr) {
        (&self.out, &self.err)
    }

    pub fn send(&mut self, line: &str) {
        let _ = self.stdin.write_all(line.as_bytes());
        let _ = self.stdin.write_all(b"\n");
        let _ = self.stdin.flush();
    }

    /// A control request (`subtype` plus fields); the reply comes back by id.
    pub fn control(&mut self, subtype: &'static str, mut fields: Value) {
        self.next += 1;
        let id = format!("aos-{}", self.next);
        fields["subtype"] = subtype.into();
        let line = json!({"type": "control_request", "request_id": id, "request": fields});
        self.pending.push((id, subtype));
        self.send(&line.to_string());
    }

    /// A user turn: text, and images as (media type, base64).
    pub fn user(&mut self, text: &str, images: &[(String, String)]) {
        let mut content: Vec<Value> = images
            .iter()
            .map(|(mt, data)| {
                json!({"type": "image", "source": {"type": "base64", "media_type": mt, "data": data}})
            })
            .collect();
        if !text.is_empty() {
            content.push(json!({"type": "text", "text": text}));
        }
        let line = json!({
            "type": "user",
            "message": {"role": "user", "content": content},
            "parent_tool_use_id": null,
            "session_id": ""
        });
        self.send(&line.to_string());
    }

    /// Complete lines read so far, and whether it is still running.
    pub fn read(&mut self) -> (Vec<Value>, bool) {
        let mut chunk = [0u8; 65536];
        let mut eof = false;
        loop {
            match self.out.read(&mut chunk) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        while let Ok(n) = self.err.read(&mut chunk) {
            if n == 0 {
                break;
            }
            self.stderr += &String::from_utf8_lossy(&chunk[..n]);
            if self.stderr.len() > 8192 {
                self.stderr.drain(..self.stderr.len() - 4096);
            }
        }
        let mut out = Vec::new();
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=nl).collect();
            if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                out.push(v);
            }
        }
        if eof {
            let _ = self.child.wait();
        }
        (out, !eof)
    }

    /// The reply to one of our control requests: what it was for.
    pub fn answered(&mut self, id: &str) -> Option<&'static str> {
        let i = self.pending.iter().position(|p| p.0 == id)?;
        Some(self.pending.remove(i).1)
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
