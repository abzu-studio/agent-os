//! Just enough MIME: a message's headers, its readable text and the names of
//! its attachments; and a plain-text reply to send.

use aoskit::b64;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Mail {
    pub name: String,
    pub addr: String,
    pub reply_to: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    /// Unix seconds.
    pub date: i64,
    pub id: String,
    pub refs: String,
    /// Sent by a list or a robot (List-Id, List-Unsubscribe, Precedence bulk).
    pub bulk: bool,
    pub text: String,
    pub atts: Vec<String>,
}

/// Headers (unfolded) and the body that follows.
fn split(raw: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, i + 4))
        .or_else(|| {
            raw.windows(2)
                .position(|w| w == b"\n\n")
                .map(|i| (i, i + 2))
        })
        .unwrap_or((raw.len(), raw.len()));
    let mut h: Vec<(String, String)> = Vec::new();
    for l in String::from_utf8_lossy(&raw[..end.0]).lines() {
        if l.starts_with([' ', '\t']) {
            if let Some(last) = h.last_mut() {
                last.1.push(' ');
                last.1.push_str(l.trim());
            }
        } else if let Some((k, v)) = l.split_once(':') {
            h.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    (h, &raw[end.1..])
}

fn get<'a>(h: &'a [(String, String)], k: &str) -> &'a str {
    h.iter().find(|x| x.0 == k).map_or("", |x| x.1.as_str())
}

/// A header parameter: `boundary`, `charset`, `name`, `filename`.
fn param(v: &str, k: &str) -> Option<String> {
    v.split(';').skip(1).find_map(|p| {
        let (a, b) = p.split_once('=')?;
        let a = a.trim().to_ascii_lowercase();
        // RFC 2231 `filename*=utf-8''name%20x`.
        if a == format!("{k}*") {
            let b = b.trim().trim_matches('"');
            let b = b.rsplit('\'').next().unwrap_or(b);
            return Some(pct(b));
        }
        (a == k).then(|| words(b.trim().trim_matches('"')))
    })
}

pub fn pct(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            o.push(v);
            i += 3;
            continue;
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

/// Bytes in a charset to text: UTF-8, Latin-1 and Windows-1252; others as UTF-8.
pub fn charset(b: &[u8], cs: &str) -> String {
    let cs = cs.to_ascii_lowercase();
    if cs.contains("8859") || cs.contains("1252") || cs == "latin1" {
        const W: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
        b.iter()
            .map(|&c| match c {
                0x80..=0x9f if cs.contains("1252") => {
                    W.chars().nth(c as usize - 0x80).unwrap_or('?')
                }
                _ => c as char,
            })
            .collect()
    } else {
        String::from_utf8_lossy(b).into_owned()
    }
}

fn qp(b: &[u8], header: bool) -> Vec<u8> {
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'_' if header => o.push(b' '),
            b'=' => {
                let h = b.get(i + 1..i + 3).unwrap_or_default();
                if let Some(v) = std::str::from_utf8(h)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    o.push(v);
                    i += 3;
                    continue;
                }
                // A soft line break.
                i += 1;
                while i < b.len() && matches!(b[i], b'\r' | b'\n' | b' ' | b'\t') {
                    let nl = b[i] == b'\n';
                    i += 1;
                    if nl {
                        break;
                    }
                }
                continue;
            }
            c => o.push(c),
        }
        i += 1;
    }
    o
}

/// RFC 2047 encoded words (`=?utf-8?B?...?=`) in a header.
pub fn words(s: &str) -> String {
    let mut o = String::new();
    let mut rest = s;
    let mut gap = String::new();
    while let Some(i) = rest.find("=?") {
        let Some((cs, enc, txt, n)) = (|| {
            let r = &rest[i + 2..];
            let (cs, r) = r.split_once('?')?;
            let (enc, r) = r.split_once('?')?;
            let end = r.find("?=")?;
            Some((
                cs,
                enc,
                &r[..end],
                i + 2 + cs.len() + 1 + enc.len() + 1 + end + 2,
            ))
        })() else {
            break;
        };
        let before = &rest[..i];
        // Whitespace between two encoded words is dropped.
        if !(before.trim().is_empty() && !o.is_empty()) {
            o.push_str(&gap);
            o.push_str(before);
        }
        gap.clear();
        let b = if enc.eq_ignore_ascii_case("b") {
            b64::dec(txt.as_bytes())
        } else {
            qp(txt.as_bytes(), true)
        };
        o.push_str(&charset(&b, cs.split('*').next().unwrap_or(cs)));
        rest = &rest[n.min(rest.len())..];
    }
    o + &gap + rest
}

/// `"Name" <a@b>` to (name, address).
pub fn addr(s: &str) -> (String, String) {
    let s = words(s);
    match (s.rfind('<'), s.rfind('>')) {
        (Some(a), Some(b)) if a < b => (
            s[..a].trim().trim_matches('"').trim().to_owned(),
            s[a + 1..b].trim().to_owned(),
        ),
        _ => (String::new(), s.trim().to_owned()),
    }
}

/// A list of addresses, split on commas outside quotes and angle brackets.
pub fn addrs(s: &str) -> Vec<String> {
    let (mut o, mut cur, mut q, mut a) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => q = !q,
            '<' => a = true,
            '>' => a = false,
            ',' if !q && !a => {
                o.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    o.push(cur);
    o.into_iter()
        .map(|x| addr(&x).1)
        .filter(|x| x.contains('@'))
        .collect()
}

/// The readable text of a part, and the names of attachments, walking multiparts.
fn walk(
    raw: &[u8],
    plain: &mut Option<String>,
    html: &mut Option<String>,
    atts: &mut Vec<(String, Vec<u8>)>,
    keep: bool,
    depth: u8,
) {
    let (h, body) = split(raw);
    let ct = get(&h, "content-type");
    let ty = ct
        .split(';')
        .next()
        .unwrap_or("text/plain")
        .trim()
        .to_ascii_lowercase();
    let ty = if ty.is_empty() {
        "text/plain".into()
    } else {
        ty
    };
    let disp = get(&h, "content-disposition");
    if ty.starts_with("multipart/") && depth < 8 {
        let Some(b) = param(ct, "boundary") else {
            return;
        };
        let mark = format!("--{b}");
        let mut parts = Vec::new();
        let mut at = None;
        let mut i = 0;
        while let Some(j) = find(&body[i..], mark.as_bytes()) {
            let k = i + j;
            if let Some(s) = at {
                parts.push(&body[s..k.saturating_sub(1)]);
            }
            let after = &body[k + mark.len()..];
            if after.starts_with(b"--") {
                at = None;
                break;
            }
            let nl = after
                .iter()
                .position(|&c| c == b'\n')
                .map_or(after.len(), |n| n + 1);
            at = Some(k + mark.len() + nl);
            i = k + mark.len();
        }
        if let Some(s) = at {
            parts.push(&body[s..]);
        }
        for p in parts {
            walk(p, plain, html, atts, keep, depth + 1);
        }
        return;
    }
    let name = param(disp, "filename").or_else(|| param(ct, "name"));
    let te = get(&h, "content-transfer-encoding").to_ascii_lowercase();
    let dec = || match te.as_str() {
        "base64" => b64::dec(body),
        "quoted-printable" => qp(body, false),
        _ => body.to_vec(),
    };
    if disp.to_ascii_lowercase().starts_with("attachment")
        || name.is_some() && !ty.starts_with("text/")
    {
        atts.push((
            name.unwrap_or_else(|| ty.clone()),
            if keep { dec() } else { Vec::new() },
        ));
        return;
    }
    if ty == "message/rfc822" && depth < 8 {
        return walk(body, plain, html, atts, keep, depth + 1);
    }
    let b = dec();
    let t = charset(&b, &param(ct, "charset").unwrap_or_default());
    match ty.as_str() {
        "text/plain" if plain.is_none() => *plain = Some(t),
        "text/html" if html.is_none() => *html = Some(t),
        _ => {}
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// HTML to readable text: blocks become lines, tags and scripts go, entities decode.
pub fn html(s: &str) -> String {
    let mut o = String::with_capacity(s.len() / 3);
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        o.push_str(&ent(&rest[..i]));
        let r = &rest[i..];
        let end = r.find('>').map_or(r.len(), |e| e + 1);
        let tag = r[1..end.saturating_sub(1).max(1)]
            .trim_start_matches('/')
            .to_ascii_lowercase();
        let name = tag
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("");
        rest = &r[end..];
        match name {
            "style" | "script" | "head" | "title" if !r[1..].starts_with('/') => {
                let close = format!("</{name}");
                rest = rest
                    .to_ascii_lowercase()
                    .find(&close)
                    .map_or("", |j| &rest[j..]);
            }
            "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "table"
            | "blockquote" => o.push('\n'),
            _ => {}
        }
    }
    o.push_str(&ent(rest));
    tidy(&o)
}

fn ent(s: &str) -> String {
    if !s.contains('&') {
        return s.replace(['\n', '\r', '\t'], " ");
    }
    let mut o = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        let r = &rest[i..];
        let Some(e) = r[..r.len().min(10)].find(';') else {
            o.push('&');
            rest = &r[1..];
            continue;
        };
        let n = &r[1..e];
        let c = match n {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "rsquo" | "lsquo" => Some('\''),
            "ldquo" | "rdquo" => Some('"'),
            _ => n
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                o.push(c);
                rest = &r[e + 1..];
            }
            None => {
                o.push('&');
                rest = &r[1..];
            }
        }
    }
    (o + rest).replace(['\n', '\r', '\t'], " ")
}

/// Trim each line, keep at most one blank line in a row, drop invisible spacers.
fn tidy(s: &str) -> String {
    let mut o = String::new();
    let mut blank = 0;
    for l in s.lines() {
        let l: String = l
            .chars()
            .filter(|c| {
                !matches!(
                    c,
                    '\u{200b}'..='\u{200f}' | '\u{feff}' | '\u{034f}' | '\u{ad}'
                )
            })
            .collect();
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            if blank > 1 || o.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        o.push_str(&l);
        o.push('\n');
    }
    o.trim_end().to_owned()
}

/// Plain text as people read it. Some senders escape it as if it were HTML,
/// or put their HTML in the plain part; both come out as text. Idempotent, so
/// text kept by an older version is cleaned again when read.
pub fn clean(p: &str) -> String {
    let p = if p.contains("&amp;") || p.contains("&#") || p.contains("&lt;") {
        p.lines().map(ent).collect::<Vec<_>>().join("\n")
    } else {
        p.replace("\r\n", "\n")
    };
    let l = p.to_ascii_lowercase();
    if ["<html", "<table", "<div", "<td", "<p>", "<p ", "<br"]
        .iter()
        .any(|t| l.contains(t))
    {
        html(&p)
    } else {
        tidy(&p)
    }
}

pub fn parse(raw: &[u8]) -> Mail {
    let (h, _) = split(raw);
    let (name, addr_) = addr(get(&h, "from"));
    let (mut plain, mut htm, mut atts) = (None, None, Vec::new());
    walk(raw, &mut plain, &mut htm, &mut atts, false, 0);
    let text = match (plain, htm) {
        (Some(p), _) if !p.trim().is_empty() => clean(&p),
        (_, Some(h)) => html(&h),
        (p, _) => p.unwrap_or_default(),
    };
    let prec = get(&h, "precedence").to_ascii_lowercase();
    Mail {
        name,
        addr: addr_,
        reply_to: addrs(get(&h, "reply-to"))
            .into_iter()
            .next()
            .unwrap_or_default(),
        to: addrs(get(&h, "to")),
        cc: addrs(get(&h, "cc")),
        subject: words(get(&h, "subject")),
        date: date(get(&h, "date")).unwrap_or(0),
        id: get(&h, "message-id").to_owned(),
        refs: get(&h, "references").to_owned(),
        bulk: !get(&h, "list-id").is_empty()
            || !get(&h, "list-unsubscribe").is_empty()
            || matches!(prec.as_str(), "bulk" | "list" | "junk"),
        text,
        atts: atts.into_iter().map(|a| a.0).collect(),
    }
}

/// The whole message as sent: its HTML (if any) and its attachments' bytes.
pub fn original(raw: &[u8]) -> (Option<String>, Vec<(String, Vec<u8>)>) {
    let (mut plain, mut htm, mut atts) = (None, None, Vec::new());
    walk(raw, &mut plain, &mut htm, &mut atts, true, 0);
    (htm, atts)
}

const MON: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAY: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// Days since 1970-01-01 from a civil date (Howard Hinnant's algorithm).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

/// (year, month 1-12, day) from days since 1970-01-01.
pub fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// An RFC 5322 date (`Tue, 1 Jul 2025 10:52:37 +0200`) to Unix seconds.
pub fn date(s: &str) -> Option<i64> {
    let s = s.split('(').next()?;
    let f: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|x| !x.is_empty())
        .collect();
    let f = if f.first()?.parse::<i64>().is_err() {
        &f[1..]
    } else {
        &f[..]
    };
    let d: i64 = f.first()?.parse().ok()?;
    let m = MON
        .iter()
        .position(|m| f.get(1).is_some_and(|x| x.eq_ignore_ascii_case(m)))? as i64
        + 1;
    let mut y: i64 = f.get(2)?.parse().ok()?;
    if y < 100 {
        y += if y < 50 { 2000 } else { 1900 };
    }
    let t: Vec<i64> = f
        .get(3)?
        .split(':')
        .filter_map(|x| x.parse().ok())
        .collect();
    let z = f.get(4).copied().unwrap_or("+0000");
    let off = match z.as_bytes().first() {
        Some(b'+' | b'-') => {
            let v: i64 = z[1..].parse().ok()?;
            let o = (v / 100 * 60 + v % 100) * 60;
            if z.starts_with('-') { -o } else { o }
        }
        _ => 0,
    };
    Some(days(y, m, d) * 86400 + t.first()? * 3600 + t.get(1)? * 60 + t.get(2).unwrap_or(&0) - off)
}

/// Unix seconds to an RFC 5322 date in UTC.
pub fn rfc(t: i64) -> String {
    let (y, m, d) = civil(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    format!(
        "{}, {d} {} {y} {:02}:{:02}:{:02} +0000",
        DAY[t.div_euclid(86400).rem_euclid(7) as usize],
        MON[m as usize - 1],
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// IMAP's SEARCH date (`1-Jul-2025`).
pub fn imap_date(t: i64) -> String {
    let (y, m, d) = civil(t.div_euclid(86400));
    format!("{d}-{}-{y}", MON[m as usize - 1])
}

/// A header value, encoded only if it isn't plain ASCII.
fn enc(s: &str) -> String {
    if s.is_ascii() {
        s.to_owned()
    } else {
        format!("=?UTF-8?B?{}?=", b64::enc(s.as_bytes()))
    }
}

pub struct Out<'a> {
    pub from: (&'a str, &'a str),
    pub to: &'a [String],
    pub cc: &'a [String],
    pub subject: &'a str,
    pub body: &'a str,
    pub reply: Option<&'a Mail>,
    pub now: i64,
}

/// The message to send, with its Message-ID. A reply threads (In-Reply-To,
/// References) and quotes the original below the text.
pub fn compose(o: &Out) -> (String, Vec<u8>) {
    let dom = o.from.1.rsplit('@').next().unwrap_or("localhost");
    let mut r = [0u8; 8];
    let _ = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut r));
    let id = format!("<{:x}.{:x}@{dom}>", o.now, u64::from_le_bytes(r));
    let mut h = String::new();
    let name = |n: &str, a: &str| {
        if n.is_empty() {
            a.to_owned()
        } else {
            format!("{} <{a}>", enc(&n.replace('"', "")))
        }
    };
    h += &format!("From: {}\r\n", name(o.from.0, o.from.1));
    h += &format!("To: {}\r\n", o.to.join(", "));
    if !o.cc.is_empty() {
        h += &format!("Cc: {}\r\n", o.cc.join(", "));
    }
    h += &format!(
        "Subject: {}\r\nDate: {}\r\nMessage-ID: {id}\r\n",
        enc(o.subject),
        rfc(o.now)
    );
    let mut body = o.body.trim_end().to_owned();
    if let Some(r) = o.reply {
        if !r.id.is_empty() {
            h += &format!(
                "In-Reply-To: {}\r\nReferences: {}\r\n",
                r.id,
                format!("{} {}", r.refs, r.id).trim()
            );
        }
        let who = if r.name.is_empty() { &r.addr } else { &r.name };
        body += &format!("\n\nOn {}, {who} wrote:\n", rfc(r.date));
        for l in r.text.lines() {
            body += &format!(">{}{l}\n", if l.starts_with('>') { "" } else { " " });
        }
    }
    h += "MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n";
    let b = b64::enc(body.replace('\n', "\r\n").as_bytes());
    for c in b.as_bytes().chunks(76) {
        h.push_str(std::str::from_utf8(c).unwrap_or_default());
        h += "\r\n";
    }
    (id, h.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        assert_eq!(
            words("=?utf-8?B?SGVsbG8=?= =?utf-8?Q?_w=C3=B6rld?="),
            "Hello wörld"
        );
        assert_eq!(words("Re: =?ISO-8859-1?Q?caf=E9?= time"), "Re: café time");
        assert_eq!(
            addr("\"Okafor, Maya\" <maya@x.example>"),
            ("Okafor, Maya".into(), "maya@x.example".into())
        );
        assert_eq!(addrs("\"A, B\" <a@x>, c@y, bad"), ["a@x", "c@y"]);
        assert_eq!(date("Tue, 1 Jul 2025 10:52:37 +0200"), Some(1751359957));
        assert_eq!(date(&rfc(1751359957)), Some(1751359957));
        assert_eq!(imap_date(1751359957), "1-Jul-2025");
    }

    #[test]
    fn bodies() {
        let m = parse(b"From: Leo <leo@x>\r\nSubject: hi\r\nContent-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/html\r\n\r\n<p>Hi&nbsp;there</p><style>x{}</style><div>Second &amp; last</div>\r\n--b1--\r\n");
        assert_eq!(m.text, "Hi there\n\nSecond & last");
        let m = parse(b"Subject: x\nContent-Type: multipart/mixed; boundary=z\n\n--z\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: quoted-printable\n\nCaf=C3=A9 soft=\nbreak\n--z\nContent-Type: application/pdf; name=\"a.pdf\"\nContent-Disposition: attachment; filename=\"a.pdf\"\n\nJVBE\n--z--\n");
        assert_eq!(
            (m.text.as_str(), m.atts.as_slice()),
            ("Café softbreak", &["a.pdf".to_owned()][..])
        );
        let m = parse(b"Subject: x\n\nHealth &amp; Sleep &#8212; ok\nline two\n");
        assert_eq!(m.text, "Health & Sleep \u{2014} ok\nline two");
        assert_eq!(clean(&m.text), m.text);
        let h = parse(b"Subject: x\n\n<table style=\"x\"><tr><td>Rate us</td></tr><tr><td>Thanks</td></tr></table>\n");
        assert_eq!(h.text, "Rate us\n\nThanks");
        assert_eq!(
            clean("&lt;p&gt;Hi&lt;/p&gt;&lt;p&gt;there&lt;/p&gt;"),
            "Hi\n\nthere"
        );
        // Cut short by a partial fetch, inside an attachment: the text still reads.
        let m = parse(b"Subject: x\nContent-Type: multipart/mixed; boundary=z\n\n--z\nContent-Type: text/plain\n\nHello\n--z\nContent-Type: application/pdf; name=a.pdf\nContent-Transfer-Encoding: base64\n\nJVBERi0x");
        assert_eq!(
            (m.text.as_str(), m.atts.as_slice()),
            ("Hello", &["a.pdf".to_owned()][..])
        );
    }

    #[test]
    fn reply() {
        let r = parse(b"From: Maya <maya@x>\r\nDate: Tue, 1 Jul 2025 09:00:00 +0000\r\nMessage-ID: <1@x>\r\nSubject: Renewal\r\n\r\nCan you sign?\r\n");
        let (id, out) = compose(&Out {
            from: ("Me", "me@y"),
            to: &["maya@x".into()],
            cc: &[],
            subject: "Re: Renewal",
            body: "Yes.",
            reply: Some(&r),
            now: 1751359957,
        });
        let back = parse(&out);
        assert_eq!(back.id, id);
        assert!(back.text.starts_with("Yes.\n\nOn Tue, 1 Jul 2025"));
        assert!(back.text.ends_with("> Can you sign?"));
        assert!(String::from_utf8_lossy(&out).contains("In-Reply-To: <1@x>"));
    }
}
