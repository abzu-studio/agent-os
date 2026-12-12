//! Signing in: a password (an app password for most providers) or OAuth, and
//! where both live: the keyring (Secret Service, through `secret-tool`).
//!
//! OAuth (Gmail, Outlook) needs a client ID registered with the provider; the
//! user's own goes in `~/.config/aosmail/oauth` (`google <id> <secret>`,
//! `microsoft <id>`). Sign-in is the provider's page in the browser, handed
//! back to a one-shot listener on this machine (RFC 8252 loopback with PKCE);
//! only the refresh token is kept, in the keyring.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

use crate::net::{Res, post};
use crate::store::{Account, Login, config};

/// Read (`value` none) or keep a secret for an address.
pub fn secret(addr: &str, kind: &str, value: Option<&str>) -> Option<String> {
    let mut c = Command::new("secret-tool");
    match value {
        Some(_) => c.args(["store", &format!("--label=Mail {addr}")]),
        None => c.arg("lookup"),
    };
    let mut p = c
        .args(["service", "aosmail", "account", addr, "kind", kind])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    p.stdin
        .take()?
        .write_all(value.unwrap_or("").as_bytes())
        .ok()?;
    let o = p.wait_with_output().ok()?;
    let v = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    (o.status.success() && (value.is_some() || !v.is_empty())).then_some(v)
}

pub fn forget(addr: &str) {
    let _ = Command::new("secret-tool")
        .args(["clear", "service", "aosmail", "account", addr])
        .status();
}

struct Provider {
    auth: &'static str,
    host: &'static str,
    path: &'static str,
    scope: &'static str,
    redirect: &'static str,
}

fn provider(l: &Login) -> Option<Provider> {
    match l {
        Login::Google => Some(Provider {
            auth: "https://accounts.google.com/o/oauth2/v2/auth",
            host: "oauth2.googleapis.com",
            path: "/token",
            scope: "https://mail.google.com/",
            redirect: "http://127.0.0.1",
        }),
        Login::Microsoft => Some(Provider {
            auth: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            host: "login.microsoftonline.com",
            path: "/common/oauth2/v2.0/token",
            scope: "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access",
            redirect: "http://localhost",
        }),
        Login::Password => None,
    }
}

/// The user's client (ID, secret) for a provider.
fn client(l: &Login) -> Res<(String, String)> {
    let want = if *l == Login::Google {
        "google"
    } else {
        "microsoft"
    };
    std::fs::read_to_string(config().join("oauth"))
        .unwrap_or_default()
        .lines()
        .find_map(|x| {
            let mut f = x.split_whitespace();
            (f.next() == Some(want)).then(|| {
                (
                    f.next().unwrap_or("").to_owned(),
                    f.next().unwrap_or("").to_owned(),
                )
            })
        })
        .filter(|c| !c.0.is_empty())
        .ok_or_else(|| {
            format!(
                "no {want} OAuth client: add `{want} <client id> [secret]` to {}",
                config().join("oauth").display()
            )
        })
}

pub fn url(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn b64url(b: &[u8]) -> String {
    aoskit::b64::enc(b)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn token_post(p: &Provider, form: &str) -> Res<serde_json::Value> {
    let b = post(p.host, p.path, form)?;
    let v: serde_json::Value =
        serde_json::from_slice(&b).map_err(|_| String::from_utf8_lossy(&b).into_owned())?;
    match v.get("error") {
        Some(e) => Err(format!(
            "{}: {}",
            e.as_str().unwrap_or("error"),
            v["error_description"].as_str().unwrap_or("")
        )),
        None => Ok(v),
    }
}

/// Sign in in the browser; keeps the refresh token in the keyring.
pub fn authorize(a: &Account) -> Res<()> {
    let p = provider(&a.login).ok_or("not an OAuth account")?;
    let (id, sec) = client(&a.login)?;
    let mut rnd = [0u8; 48];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut rnd))
        .map_err(|e| e.to_string())?;
    let verifier = b64url(&rnd[..32]);
    let state = b64url(&rnd[32..]);
    let challenge =
        b64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let redirect = format!(
        "{}:{}",
        p.redirect,
        l.local_addr().map_err(|e| e.to_string())?.port()
    );
    let go = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={challenge}&code_challenge_method=S256&state={state}&login_hint={}&access_type=offline&prompt=consent",
        p.auth,
        url(&id),
        url(&redirect),
        url(p.scope),
        url(&a.addr)
    );
    println!("Sign in in your browser. If it didn't open, go to:\n{go}\n");
    let _ = Command::new("xdg-open")
        .arg(&go)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let (s, _) = l.accept().map_err(|e| e.to_string())?;
    let mut first = String::new();
    BufReader::new(&s)
        .read_line(&mut first)
        .map_err(|e| e.to_string())?;
    let q = first
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .split_once('?')
        .map_or("", |x| x.1)
        .to_owned();
    let get = |k: &str| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
            .map(|v| v.replace('+', " "))
            .map(|v| crate::mime::pct(&v))
    };
    let msg = if get("code").is_some() {
        "Signed in. You can close this tab."
    } else {
        "Sign-in failed. You can close this tab."
    };
    let _ = (&s).write_all(
        format!("HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\n{msg}\n").as_bytes(),
    );
    if get("state").as_deref() != Some(state.as_str()) {
        return Err(get("error_description")
            .or(get("error"))
            .unwrap_or_else(|| "sign-in was not completed".into()));
    }
    let code = get("code").ok_or("no code")?;
    let mut form = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={verifier}",
        url(&code),
        url(&redirect),
        url(&id)
    );
    if !sec.is_empty() {
        form += &format!("&client_secret={}", url(&sec));
    }
    let v = token_post(&p, &form)?;
    let r = v["refresh_token"]
        .as_str()
        .ok_or("no refresh token in the answer")?;
    secret(&a.addr, "refresh", Some(r)).ok_or("could not keep the token (no keyring?)")?;
    Ok(())
}

/// What to sign in with now: the password, or a fresh access token.
pub fn credential(a: &Account) -> Res<String> {
    let Some(p) = provider(&a.login) else {
        return secret(&a.addr, "password", None)
            .ok_or_else(|| format!("no password for {} in the keyring", a.addr));
    };
    let (id, sec) = client(&a.login)?;
    let r = secret(&a.addr, "refresh", None)
        .ok_or_else(|| format!("{}: sign in again (aosmail add)", a.addr))?;
    let mut form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        url(&r),
        url(&id)
    );
    if !sec.is_empty() {
        form += &format!("&client_secret={}", url(&sec));
    }
    let v = token_post(&p, &form)?;
    // Microsoft rotates refresh tokens.
    if let Some(n) = v["refresh_token"].as_str().filter(|n| *n != r) {
        let _ = secret(&a.addr, "refresh", Some(n));
    }
    v["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "no access token".into())
}
