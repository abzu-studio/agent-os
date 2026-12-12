//! Accounts and the local mail store: each inbox's recent messages with the
//! agent's lane, brief and draft (`~/.local/state/aosmail/<address>.json`),
//! and their text beside it (`<address>/<uid>`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from)
}

pub fn config() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map_or_else(|| home().join(".config"), PathBuf::from)
        .join("aosmail")
}

pub fn state() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(|| home().join(".local/state"), PathBuf::from)
        .join("aosmail")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Login {
    Password,
    Google,
    Microsoft,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub addr: String,
    /// The sign-in name, when it isn't the address (a custom domain on iCloud).
    pub user: String,
    pub imap: (String, u16),
    pub smtp: (String, u16),
    pub login: Login,
    pub name: String,
}

pub fn hostport(s: &str, port: u16) -> (String, u16) {
    match s.rsplit_once(':') {
        Some((h, p)) => (h.into(), p.parse().unwrap_or(port)),
        None => (s.into(), port),
    }
}

impl Account {
    /// `<address>[=<sign-in name>] <imap host[:port]> <smtp host[:port]> <password|google|microsoft> [display name]`
    pub fn parse(l: &str) -> Option<Self> {
        let l = l.split('#').next()?.trim();
        let mut f = l.splitn(5, char::is_whitespace).filter(|x| !x.is_empty());
        let (addr, imap, smtp, login) = (f.next()?, f.next()?, f.next()?, f.next()?);
        let (addr, user) = addr.split_once('=').unwrap_or((addr, addr));
        Some(Account {
            addr: addr.into(),
            user: user.into(),
            imap: hostport(imap, 993),
            smtp: hostport(smtp, 587),
            login: match login {
                "google" => Login::Google,
                "microsoft" => Login::Microsoft,
                _ => Login::Password,
            },
            name: f.next().unwrap_or("").trim().into(),
        })
    }

    pub fn line(&self) -> String {
        let l = match self.login {
            Login::Password => "password",
            Login::Google => "google",
            Login::Microsoft => "microsoft",
        };
        let who = if self.user == self.addr {
            self.addr.clone()
        } else {
            format!("{}={}", self.addr, self.user)
        };
        format!(
            "{who} {}:{} {}:{} {l} {}",
            self.imap.0, self.imap.1, self.smtp.0, self.smtp.1, self.name
        )
        .trim_end()
        .to_owned()
    }
}

pub fn accounts() -> Vec<Account> {
    std::fs::read_to_string(config().join("accounts"))
        .unwrap_or_default()
        .lines()
        .filter_map(Account::parse)
        .collect()
}

/// The agent sorts every sync by itself: `agent = auto` in
/// ~/.config/aosmail/config. Off by default, so it runs only when asked.
pub fn auto() -> bool {
    std::fs::read_to_string(config().join("config"))
        .unwrap_or_default()
        .lines()
        .any(|l| l.split('#').next().unwrap_or("").replace(' ', "") == "agent=auto")
}

/// What the agent (or the user) decided a message is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    /// Not sorted yet.
    #[default]
    New,
    /// Needs you.
    Focus,
    /// Worth knowing, nothing to do.
    Fyi,
    /// Receipts, newsletters, alerts: kept out of the way.
    Filed,
    /// Put off until `until`.
    Later,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub uid: u32,
    pub date: i64,
    pub name: String,
    pub addr: String,
    pub reply_to: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub msgid: String,
    pub refs: String,
    pub bulk: bool,
    pub atts: Vec<String>,
    pub seen: bool,
    pub lane: Lane,
    /// For filed mail: receipts, newsletters, alerts, social, other.
    pub kind: String,
    /// The agent's one line: what it is and what it asks of you.
    pub brief: String,
    /// When it's due, in the sender's words ("Fri", "today").
    pub due: String,
    /// The reply to send; the agent's until the user edits it.
    pub draft: String,
    pub tone: String,
    /// Later: back in focus from this Unix time.
    pub until: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Inbox {
    pub validity: u64,
    pub archive: String,
    pub sent: String,
    pub trash: String,
    pub items: Vec<Item>,
}

impl Inbox {
    fn path(addr: &str) -> PathBuf {
        state().join(format!("{addr}.json"))
    }

    pub fn load(addr: &str) -> Self {
        std::fs::read(Self::path(addr))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, addr: &str) {
        let p = Self::path(addr);
        let _ = std::fs::create_dir_all(state());
        let tmp = p.with_extension("tmp");
        if let Ok(b) = serde_json::to_vec(self)
            && std::fs::write(&tmp, b).is_ok()
        {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// A message's text, kept beside the store.
pub fn text(addr: &str, uid: u32) -> String {
    std::fs::read_to_string(state().join(addr).join(uid.to_string()))
        .map_or_else(|_| String::new(), |t| crate::mime::clean(&t))
}

pub fn keep_text(addr: &str, uid: u32, t: &str) {
    let d = state().join(addr);
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join(uid.to_string()), t);
}

pub fn drop_text(addr: &str, uid: u32) {
    let _ = std::fs::remove_file(state().join(addr).join(uid.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_lines() {
        let a = Account::parse("me@x.example imap.x.example smtp.x.example:465 password Me Myself")
            .unwrap();
        assert_eq!(
            (a.imap.1, a.smtp.1, a.name.as_str()),
            (993, 465, "Me Myself")
        );
        assert_eq!(Account::parse(&a.line()), Some(a));
        assert!(Account::parse("# nothing").is_none());
        let l = "me@x.example=me@icloud.com imap.mail.me.com:993 smtp.mail.me.com:587 password";
        let b = Account::parse(l).unwrap();
        assert_eq!(
            (b.addr.as_str(), b.user.as_str()),
            ("me@x.example", "me@icloud.com")
        );
        assert_eq!(b.line(), l);
    }
}
