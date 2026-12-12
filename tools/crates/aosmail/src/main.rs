//! `aosmail`: Agent OS mail, agent first.
//!
//! The window opens on your agent's brief of the inbox (what needs you, what's
//! worth knowing, what it filed); Enter takes you through what needs you one
//! thread at a time, each with its brief and a drafted reply you edit and send
//! by holding Send. Nothing is sent any other way.
//!
//! One binary: the window (no arguments), the engine (`serve`, socket
//! activated), account setup (`add`) and a few commands for scripts.

mod agent;
mod auth;
mod imap;
mod mime;
mod net;
mod paint;
mod serve;
mod setup;
mod smtp;
mod store;
mod ui;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

const USAGE: &str = "usage: aosmail [command]
  (none)            the window: your agent's brief, then one thread at a time
  add [address]     add an account (in a terminal): the servers of known providers
                    (also on your own domain) fill in, then a password or sign-in
  remove <address>  remove an account and its keyring entries
  accounts          list accounts
  sync              fetch and sort new mail now; notifies if something needs you
  serve             the engine (started by aosmail.socket)
  --preview FILE    render the window with sample mail to a PPM image";

fn main() -> ExitCode {
    aoskit::log_panics("aosmail");
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        None => ui::run(),
        Some("serve") => serve::serve(),
        Some("add") => setup::add(a.get(1).map(String::as_str)),
        Some("remove") => setup::remove(a.get(1).map_or("", String::as_str)),
        Some("accounts") => {
            for x in store::accounts() {
                println!("{}", x.line());
            }
            Ok(())
        }
        Some("sync") => sync(),
        Some("--preview") => ui::preview(a.get(1).map_or("aosmail.ppm", String::as_str)),
        Some("-V" | "--version") => {
            println!("aosmail {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    };
    let code = match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aosmail: {e}");
            ExitCode::FAILURE
        }
    };
    // Opened by the window in its own terminal: keep the result on screen.
    if std::env::var_os("AOSMAIL_PAUSE").is_some() {
        print!("\nPress Enter to close.");
        let _ = std::io::stdout().flush();
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    code
}

/// Ask the engine to sync, and wait until it has sorted what came in.
fn sync() -> net::Res<()> {
    let mut s = UnixStream::connect(serve::sock())
        .map_err(|e| format!("the engine isn't reachable: {e}"))?;
    s.write_all(b"follow\nsync\n").map_err(|e| e.to_string())?;
    let mut started = false;
    for l in BufReader::new(s).lines() {
        let l = l.map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_str(&l).unwrap_or_default();
        let busy = v["state"]["busy"].as_str().unwrap_or("");
        started |= !busy.is_empty();
        if started && busy.is_empty() {
            let err = v["state"]["err"].as_str().unwrap_or("");
            return if err.is_empty() {
                Ok(())
            } else {
                Err(err.into())
            };
        }
    }
    Ok(())
}
