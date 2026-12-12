//! `aosmail add`: an account, in a terminal (the window opens one), so a
//! password is typed only into the system's own no-echo prompt and goes
//! straight to the keyring. Known providers need just the address.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

use crate::imap::{Auth, Imap};
use crate::net::Res;
use crate::store::{Account, Login, accounts, config, hostport};
use crate::{auth, serve};

/// (domains, IMAP, SMTP, login, the note shown before asking).
const KNOWN: &[(&[&str], &str, &str, Login, &str)] = &[
    (
        &["gmail.com", "googlemail.com"],
        "imap.gmail.com:993",
        "smtp.gmail.com:465",
        Login::Google,
        "Gmail: use an app password (myaccount.google.com/apppasswords, needs 2-Step Verification), or sign in with your own OAuth client (see aosmail's README).",
    ),
    (
        &["outlook.com", "hotmail.com", "live.com", "msn.com"],
        "outlook.office365.com:993",
        "smtp-mail.outlook.com:587",
        Login::Microsoft,
        "Outlook.com signs in with OAuth only: add your own client ID to ~/.config/aosmail/oauth (see aosmail's README).",
    ),
    (
        &["icloud.com", "me.com", "mac.com"],
        "imap.mail.me.com:993",
        "smtp.mail.me.com:587",
        Login::Password,
        "iCloud: use an app-specific password (account.apple.com).",
    ),
    (
        &["fastmail.com", "fastmail.fm"],
        "imap.fastmail.com:993",
        "smtp.fastmail.com:465",
        Login::Password,
        "Fastmail: use an app password (Settings > Privacy & Security).",
    ),
    (
        &["yahoo.com", "ymail.com"],
        "imap.mail.yahoo.com:993",
        "smtp.mail.yahoo.com:465",
        Login::Password,
        "Yahoo: use an app password (Account security).",
    ),
];

fn ask(q: &str, def: &str) -> String {
    if def.is_empty() {
        print!("{q}: ");
    } else {
        print!("{q} [{def}]: ");
    }
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().lock().read_line(&mut s);
    let s = s.trim();
    if s.is_empty() { def.into() } else { s.into() }
}

fn password(q: &str) -> Res<String> {
    let o = Command::new("systemd-ask-password")
        .arg(q)
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("systemd-ask-password: {e}"))?;
    let p = String::from_utf8_lossy(&o.stdout)
        .trim_end_matches('\n')
        .to_owned();
    if p.is_empty() {
        Err("no password given".into())
    } else {
        Ok(p)
    }
}

pub fn add() -> Res<()> {
    let addr = ask("Email address", "");
    let dom = addr
        .rsplit_once('@')
        .map(|x| x.1.to_ascii_lowercase())
        .ok_or("not an email address")?;
    if accounts().iter().any(|a| a.addr == addr) {
        return Err(format!(
            "{addr} is already added (aosmail remove {addr} first)"
        ));
    }
    let name = ask("Your name, as recipients see it", "");
    let known = KNOWN.iter().find(|k| k.0.contains(&dom.as_str()));
    let (imap, smtp, mut login) = match known {
        Some(k) => {
            println!("{}", k.4);
            (k.1.to_owned(), k.2.to_owned(), k.3.clone())
        }
        None => (
            ask("IMAP server (TLS)", &format!("imap.{dom}:993")),
            ask(
                "SMTP server (465 TLS or 587 STARTTLS)",
                &format!("smtp.{dom}:587"),
            ),
            Login::Password,
        ),
    };
    let has_client = |w: &str| {
        std::fs::read_to_string(config().join("oauth"))
            .unwrap_or_default()
            .lines()
            .any(|l| l.starts_with(w))
    };
    if login == Login::Google
        && !(has_client("google")
            && ask("Sign in with Google (g) or an app password (p)?", "g") == "g")
    {
        login = Login::Password;
    }
    if login == Login::Microsoft && !has_client("microsoft") {
        return Err("no Microsoft OAuth client yet".into());
    }
    let a = Account {
        addr: addr.clone(),
        imap: hostport(&imap, 993),
        smtp: hostport(&smtp, 587),
        login,
        name,
    };
    if a.login == Login::Password {
        let p = password(&format!("Password for {addr}:"))?;
        print!("Checking… ");
        let _ = std::io::stdout().flush();
        Imap::login(&a.imap.0, a.imap.1, &a.addr, Auth::Password(&p))?.logout();
        auth::secret(&a.addr, "password", Some(&p))
            .ok_or("could not keep the password (is the keyring unlocked?)")?;
    } else {
        auth::authorize(&a)?;
        print!("Checking… ");
        let _ = std::io::stdout().flush();
        let t = auth::credential(&a)?;
        Imap::login(&a.imap.0, a.imap.1, &a.addr, Auth::Token(&t))?.logout();
    }
    println!("signed in.");
    let f = config().join("accounts");
    let _ = std::fs::create_dir_all(config());
    let mut body = std::fs::read_to_string(&f).unwrap_or_default();
    body += &a.line();
    body.push('\n');
    std::fs::write(&f, body).map_err(|e| e.to_string())?;
    restart();
    println!("Added. Mail is fetching and sorting it now.");
    let _ = Command::new("aosmail")
        .arg("sync")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Ok(())
}

pub fn remove(addr: &str) -> Res<()> {
    let f = config().join("accounts");
    let body = std::fs::read_to_string(&f).unwrap_or_default();
    let keep: Vec<&str> = body
        .lines()
        .filter(|l| Account::parse(l).is_none_or(|a| a.addr != addr))
        .collect();
    if keep.len() == body.lines().count() {
        return Err(format!("no account {addr}"));
    }
    std::fs::write(&f, keep.join("\n") + "\n").map_err(|e| e.to_string())?;
    auth::forget(addr);
    let s = crate::store::state();
    let _ = std::fs::remove_file(s.join(format!("{addr}.json")));
    let _ = std::fs::remove_dir_all(s.join(addr));
    restart();
    Ok(())
}

/// The engine reads accounts at start: restart it if it runs.
fn restart() {
    if std::os::unix::net::UnixStream::connect(serve::sock()).is_ok() {
        let _ = Command::new("systemctl")
            .args(["--user", "restart", "aosmail.service"])
            .status();
    }
}
