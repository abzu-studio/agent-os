//! Sending: SMTP submission over implicit TLS (465) or STARTTLS (587).

use crate::imap::Auth;
use crate::net::{Res, Wire};

/// The server's answer: its code and last line.
fn reply(w: &mut Wire) -> Res<(u16, String)> {
    loop {
        let l = String::from_utf8_lossy(&w.line()?).into_owned();
        let code = l
            .get(..3)
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| format!("SMTP: {l}"))?;
        if l.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, l));
        }
    }
}

fn ok(w: &mut Wire, c: &str, want: u16) -> Res<()> {
    w.send(format!("{c}\r\n").as_bytes())?;
    match reply(w)? {
        (n, _) if n / 100 == want / 100 => Ok(()),
        (_, l) => Err(l),
    }
}

pub fn send(
    host: &str,
    port: u16,
    user: &str,
    auth: Auth,
    from: &str,
    to: &[String],
    msg: &[u8],
) -> Res<()> {
    let mut w = if port == 465 {
        Wire::tls(host, port)?
    } else {
        Wire::plain(host, port)?
    };
    reply(&mut w)?;
    ok(&mut w, "EHLO agent-os", 250)?;
    if port != 465 {
        ok(&mut w, "STARTTLS", 220)?;
        w = w.starttls(host)?;
        ok(&mut w, "EHLO agent-os", 250)?;
    }
    let sasl = match auth {
        Auth::Password(p) => format!(
            "AUTH PLAIN {}",
            aoskit::b64::enc(format!("\0{user}\0{p}").as_bytes())
        ),
        Auth::Token(t) => format!(
            "AUTH XOAUTH2 {}",
            aoskit::b64::enc(format!("user={user}\x01auth=Bearer {t}\x01\x01").as_bytes())
        ),
    };
    w.send(format!("{sasl}\r\n").as_bytes())?;
    match reply(&mut w)? {
        (235, _) => {}
        (334, _) => {
            // XOAUTH2's error challenge: an empty line ends it.
            w.send(b"\r\n")?;
            return Err(reply(&mut w)?.1);
        }
        (_, l) => return Err(l),
    }
    ok(&mut w, &format!("MAIL FROM:<{from}>"), 250)?;
    for t in to {
        ok(&mut w, &format!("RCPT TO:<{t}>"), 250)?;
    }
    ok(&mut w, "DATA", 354)?;
    // Dot-stuff lines that start with a dot.
    let mut data = Vec::with_capacity(msg.len() + 8);
    for l in msg.split(|&c| c == b'\n') {
        if l.starts_with(b".") {
            data.push(b'.');
        }
        data.extend_from_slice(l);
        data.push(b'\n');
    }
    data.pop();
    if !data.ends_with(b"\r\n") {
        data.extend_from_slice(b"\r\n");
    }
    data.extend_from_slice(b".\r\n");
    w.send(&data)?;
    match reply(&mut w)? {
        (250, _) => {}
        (_, l) => return Err(l),
    }
    let _ = ok(&mut w, "QUIT", 221);
    Ok(())
}
