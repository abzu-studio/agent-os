//! `aosclip`: clipboard history and screenshots for Agent OS.
//!
//! No daemon of its own. On Linux `aosclip watch` becomes `wl-paste --watch`,
//! which sleeps on the Wayland socket and runs `aosclip store` once per copy;
//! everything else is a short command bound to a key (`wayland`). On macOS the
//! app (`macos/`) watches the pasteboard and keeps the same history through
//! `store`, `list` and `get`, and hands captures to your agent with `ask`.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use aosclip::{History, preview};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
use wayland::*;

#[cfg(target_os = "linux")]
const USAGE: &str = "usage: aosclip <command>
  watch          keep every copy in the history (run once at login)
  pick           choose from the history in a menu and copy it
  list           the history, newest first: <id><TAB><preview> per line
  get <id>       an entry's bytes, on stdout
  copy <id>      copy a history entry again
  delete <id>    forget one entry
  clear          forget the whole history and empty the clipboard
  shot           capture a region: saved to Pictures/Screenshots and copied
  shot screen    capture the focused screen
  ocr            copy the text in a region
  ask            capture a region and ask your AI agent about it
  store          keep the copy on stdin (what watch runs)";

#[cfg(target_os = "macos")]
const USAGE: &str = "usage: aosclip <command>
  list           the history, newest first: <id><TAB><preview> per line
  get <id>       an entry's bytes, on stdout
  delete <id>    forget one entry
  clear          forget the whole history
  store          keep the copy on stdin
  ask <file> [question]  open your AI agent in Terminal about a file";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let h = History::default();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["store"] => store(&h),
        ["list"] => {
            let mut o = io::stdout().lock();
            h.list()
                .iter()
                .try_for_each(|e| writeln!(o, "{}\t{}", e.id, line(&h, &e.id)))
        }
        ["get", id] => h.get(id).and_then(|b| io::stdout().write_all(&b)),
        ["delete", id] => h.delete(id),
        #[cfg(target_os = "macos")]
        ["clear"] => {
            h.clear();
            Ok(())
        }
        #[cfg(target_os = "macos")]
        ["ask", file, ref q @ ..] => mac::ask(file, &q.join(" ")),
        #[cfg(target_os = "linux")]
        ["clear"] => {
            h.clear();
            run(std::process::Command::new("wl-copy").arg("--clear")).map(drop)
        }
        #[cfg(target_os = "linux")]
        ["watch"] => watch(),
        #[cfg(target_os = "linux")]
        ["pick"] => pick(&h),
        #[cfg(target_os = "linux")]
        ["copy", id] => h.get(id).and_then(|b| copy(&b)),
        #[cfg(target_os = "linux")]
        ["shot"] => shot(false).map(drop),
        #[cfg(target_os = "linux")]
        ["shot", "screen"] => shot(true).map(drop),
        #[cfg(target_os = "linux")]
        ["ocr"] => ocr(),
        #[cfg(target_os = "linux")]
        ["ask"] => ask(),
        _ => {
            println!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    r.map_or_else(
        |e| {
            eprintln!("aosclip: {e}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}

fn line(h: &History, id: &str) -> String {
    preview(&h.head(id, 1024).unwrap_or_default(), 90)
}

fn store(h: &History) -> io::Result<()> {
    let mut b = Vec::new();
    io::stdin()
        .take(aosclip::MAX as u64 + 1)
        .read_to_end(&mut b)?;
    // wl-paste marks copies from password managers "sensitive": never kept.
    // (The macOS app skips concealed copies before they get here.)
    if cfg!(not(target_os = "linux")) || std::env::var("CLIPBOARD_STATE").is_ok_and(|s| s == "data")
    {
        h.add(&b)?;
    }
    Ok(())
}
