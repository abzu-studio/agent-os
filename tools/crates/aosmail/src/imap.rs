//! A small IMAP4rev1 client: sign in, the inbox's messages since a date, and
//! moving one to the archive. Implicit TLS (port 993).

use crate::net::{Res, Wire};

pub struct Imap {
    w: Wire,
    tag: u32,
    caps: String,
}

/// An untagged answer: its text with each literal replaced by `\0`, and the literals.
pub struct Line {
    pub text: String,
    pub lits: Vec<Vec<u8>>,
}

pub enum Auth<'a> {
    Password(&'a str),
    Token(&'a str),
}

/// A quoted string.
/// How much of a message is fetched: its text comes first, attachments after.
const PART: usize = 128 * 1024;

pub fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Imap {
    pub fn login(host: &str, port: u16, user: &str, auth: Auth) -> Res<Self> {
        let mut w = Wire::tls(host, port)?;
        let hi = String::from_utf8_lossy(&w.line()?).into_owned();
        if !hi.starts_with("* OK") && !hi.starts_with("* PREAUTH") {
            return Err(format!("{host}: {hi}"));
        }
        let mut i = Imap {
            w,
            tag: 0,
            caps: String::new(),
        };
        match auth {
            Auth::Password(p) if p.contains(['\r', '\n']) => return Err("bad password".into()),
            Auth::Password(p) => i.cmd(&format!("LOGIN {} {}", q(user), q(p)))?,
            Auth::Token(t) => {
                let s = format!("user={user}\x01auth=Bearer {t}\x01\x01");
                i.cmd(&format!(
                    "AUTHENTICATE XOAUTH2 {}",
                    aoskit::b64::enc(s.as_bytes())
                ))?
            }
        };
        let c = i.cmd("CAPABILITY")?;
        i.caps = c
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(i)
    }

    /// Run a command; its untagged answers, or the server's reason on NO/BAD.
    pub fn cmd(&mut self, c: &str) -> Res<Vec<Line>> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        self.w.send(format!("{tag} {c}\r\n").as_bytes())?;
        let mut out = Vec::new();
        loop {
            let mut l = self.w.line()?;
            if l.starts_with(b"+") {
                // A SASL challenge is an error report: answer empty to end it.
                self.w.send(b"\r\n")?;
                continue;
            }
            let mut line = Line {
                text: String::new(),
                lits: Vec::new(),
            };
            // Literals: `{n}` ends the line, n bytes follow, then the line goes on.
            loop {
                let n = (l.last() == Some(&b'}'))
                    .then(|| l.iter().rposition(|&c| c == b'{'))
                    .flatten()
                    .and_then(|i| {
                        std::str::from_utf8(&l[i + 1..l.len() - 1])
                            .ok()?
                            .parse()
                            .ok()
                            .map(|n| (i, n))
                    });
                match n {
                    Some((i, n)) => {
                        line.text += &String::from_utf8_lossy(&l[..i]);
                        line.text.push('\0');
                        line.lits.push(self.w.take(n)?);
                        l = self.w.line()?;
                    }
                    None => {
                        line.text += &String::from_utf8_lossy(&l);
                        break;
                    }
                }
            }
            if let Some(r) = line.text.strip_prefix(&tag) {
                let r = r.trim();
                return if r.starts_with("OK") {
                    Ok(out)
                } else {
                    Err(r
                        .trim_start_matches("NO")
                        .trim_start_matches("BAD")
                        .trim()
                        .to_owned())
                };
            }
            out.push(line);
        }
    }

    pub fn has(&self, cap: &str) -> bool {
        self.caps
            .split_whitespace()
            .any(|c| c.eq_ignore_ascii_case(cap))
    }

    /// Select the inbox: its UIDVALIDITY.
    pub fn inbox(&mut self) -> Res<u64> {
        let r = self.cmd("SELECT INBOX")?;
        Ok(r.iter()
            .find_map(|l| num_after(&l.text, "UIDVALIDITY "))
            .unwrap_or(0))
    }

    /// UIDs in the selected mailbox from `since` (an IMAP date) on.
    /// The uids a search matches, such as `SINCE 1-Jul-2025` or `UNSEEN SINCE ..`.
    pub fn search(&mut self, what: &str) -> Res<Vec<u32>> {
        let r = self.cmd(&format!("UID SEARCH {what}"))?;
        Ok(r.iter()
            .filter_map(|l| l.text.strip_prefix("* SEARCH"))
            .flat_map(|s| s.split_whitespace().filter_map(|n| n.parse().ok()))
            .collect())
    }

    /// (uid, seen, raw): up to PART bytes of each message: the headers and text, not big attachments.
    pub fn fetch(&mut self, uids: &[u32]) -> Res<Vec<(u32, bool, Vec<u8>)>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set: Vec<String> = uids.iter().map(u32::to_string).collect();
        let r = self.cmd(&format!(
            "UID FETCH {} (UID FLAGS BODY.PEEK[]<0.{PART}>)",
            set.join(",")
        ))?;
        Ok(r.into_iter()
            .filter(|l| l.text.contains(" FETCH "))
            .filter_map(|mut l| {
                let uid = num_after(&l.text, "UID ")? as u32;
                let seen = l.text.contains("\\Seen");
                Some((uid, seen, l.lits.pop()?))
            })
            .collect())
    }

    /// One whole message, attachments and all.
    pub fn whole(&mut self, uid: u32) -> Res<Vec<u8>> {
        let mut r = self.cmd(&format!("UID FETCH {uid} (BODY.PEEK[])"))?;
        r.iter_mut()
            .find(|l| l.text.contains(" FETCH "))
            .and_then(|l| l.lits.pop())
            .ok_or_else(|| "the message is gone from the server".into())
    }

    /// Mark read or unread.
    pub fn seen(&mut self, uid: u32, on: bool) -> Res<()> {
        let op = if on { '+' } else { '-' };
        self.cmd(&format!("UID STORE {uid} {op}FLAGS.SILENT (\\Seen)"))
            .map(drop)
    }

    /// The mailboxes marked `\Archive` (else Gmail's `\All`, else a new
    /// "Archive"), `\Sent` and `\Trash`.
    pub fn special(&mut self) -> (String, String, String) {
        let r = self.cmd("LIST \"\" \"*\"").unwrap_or_default();
        let find = |want: &str| r.iter().find(|l| l.text.contains(want)).and_then(mailbox);
        let sent = find("\\Sent").unwrap_or_default();
        let arch = find("\\Archive")
            .or_else(|| find("\\All"))
            .unwrap_or_else(|| {
                let _ = self.cmd("CREATE Archive");
                "Archive".into()
            });
        (
            arch,
            sent,
            find("\\Trash").unwrap_or_else(|| "Trash".into()),
        )
    }

    /// Keep a sent message in a mailbox.
    pub fn append(&mut self, to: &str, msg: &[u8]) -> Res<()> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        self.w
            .send(format!("{tag} APPEND {} (\\Seen) {{{}}}\r\n", q(to), msg.len()).as_bytes())?;
        if !self.w.line()?.starts_with(b"+") {
            return Err("the server refused the message".into());
        }
        self.w.send(msg)?;
        self.w.send(b"\r\n")?;
        loop {
            let l = String::from_utf8_lossy(&self.w.line()?).into_owned();
            if let Some(r) = l.strip_prefix(&tag) {
                return if r.trim().starts_with("OK") {
                    Ok(())
                } else {
                    Err(r.trim().into())
                };
            }
        }
    }

    /// Mark read and move out of the selected mailbox.
    pub fn file(&mut self, uid: u32, to: &str) -> Res<()> {
        self.cmd(&format!("UID STORE {uid} +FLAGS.SILENT (\\Seen)"))?;
        if self.has("MOVE") {
            self.cmd(&format!("UID MOVE {uid} {}", q(to)))?;
        } else {
            self.cmd(&format!("UID COPY {uid} {}", q(to)))?;
            self.cmd(&format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"))?;
            let e = if self.has("UIDPLUS") {
                format!("UID EXPUNGE {uid}")
            } else {
                "EXPUNGE".into()
            };
            self.cmd(&e)?;
        }
        Ok(())
    }

    pub fn logout(mut self) {
        let _ = self.cmd("LOGOUT");
    }
}

fn num_after(s: &str, k: &str) -> Option<u64> {
    let i = s.find(k)? + k.len();
    s[i..]
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// The mailbox name at the end of a LIST line: quoted, a literal, or an atom.
fn mailbox(l: &Line) -> Option<String> {
    if l.text.ends_with('\0') {
        return l
            .lits
            .last()
            .map(|b| String::from_utf8_lossy(b).into_owned());
    }
    let t = l.text.trim_end();
    if let Some(t) = t.strip_suffix('"') {
        let i = t.rfind(" \"")?;
        return Some(t[i + 2..].replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    t.rsplit(' ').next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let l = |t: &str| Line {
            text: t.into(),
            lits: vec![],
        };
        assert_eq!(
            mailbox(&l(
                "* LIST (\\HasNoChildren \\All) \"/\" \"[Gmail]/All Mail\""
            ))
            .as_deref(),
            Some("[Gmail]/All Mail")
        );
        assert_eq!(
            mailbox(&l("* LIST (\\Archive) \".\" Archive")).as_deref(),
            Some("Archive")
        );
        assert_eq!(
            num_after("* OK [UIDVALIDITY 1234] ok", "UIDVALIDITY "),
            Some(1234)
        );
        assert_eq!(q("a\"b\\"), "\"a\\\"b\\\\\"");
    }
}
