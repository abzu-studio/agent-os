//! YouTube Music's own web API (InnerTube), for the home feed, the library
//! and likes. curl does the HTTPS; signed in, it sends the account's cookie
//! jar and the SAPISIDHASH header the web player sends.

use crate::json::{J, q};
use std::path::Path;

pub const ORIGIN: &str = "https://music.youtube.com";
const CLIENT: &str = r#""clientName":"WEB_REMIX","clientVersion":"1.20251201.01.00","hl":"en""#;

/// curl's arguments for one InnerTube call; `body` is the JSON after the
/// context. `visitor`: the visitorData of the page this one continues.
pub fn call(endpoint: &str, body: &str, jar: &Path, visitor: &str) -> Vec<String> {
    let mut a: Vec<String> = [
        "-sfm",
        "20",
        "--compressed",
        "-H",
        "Content-Type: application/json",
        "-H",
        "Origin: https://music.youtube.com",
        "-H",
        "X-Origin: https://music.youtube.com",
    ]
    .map(String::from)
    .into();
    if let Some(h) = auth(jar) {
        a.extend([
            "-b".into(),
            jar.display().to_string(),
            "-H".into(),
            h,
            "-H".into(),
            "X-Goog-AuthUser: 0".into(),
        ]);
    }
    let mut client = CLIENT.to_owned();
    if !visitor.is_empty() {
        a.extend(["-H".into(), format!("X-Goog-Visitor-Id: {visitor}")]);
        client += &format!(",\"visitorData\":{}", q(visitor));
    }
    let sep = if endpoint.contains('?') { '&' } else { '?' };
    a.extend([
        "--data".into(),
        format!(
            "{{\"context\":{{\"client\":{{{client}}}}}{}{body}}}",
            if body.is_empty() { "" } else { "," }
        ),
        format!("{ORIGIN}/youtubei/v1/{endpoint}{sep}prettyPrint=false"),
    ]);
    a
}

/// The Authorization header: SHA-1 of "<time> <SAPISID> <origin>".
fn auth(jar: &Path) -> Option<String> {
    let jar = std::fs::read_to_string(jar).ok()?;
    let sid = jar.lines().find_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.len() == 7 && f[0].ends_with("youtube.com") && f[5] == "SAPISID")
            .then(|| f[6].to_owned())
    })?;
    let t = crate::now() as u64;
    let h: String = sha1(format!("{t} {sid} {ORIGIN}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(format!("Authorization: SAPISIDHASH {t}_{h}"))
}

fn sha1(m: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut d = m.to_vec();
    d.push(0x80);
    while d.len() % 64 != 56 {
        d.push(0);
    }
    d.extend_from_slice(&((m.len() as u64) * 8).to_be_bytes());
    for c in d.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..80 {
            w[i] = if i < 16 {
                u32::from_be_bytes([c[4 * i], c[4 * i + 1], c[4 * i + 2], c[4 * i + 3]])
            } else {
                (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
            };
        }
        let [mut a, mut b, mut cc, mut dd, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & cc) | (!b & dd), 0x5A827999),
                1 => (b ^ cc ^ dd, 0x6ED9EBA1),
                2 => ((b & cc) | (b & dd) | (cc & dd), 0x8F1BBCDC),
                _ => (b ^ cc ^ dd, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            (e, dd, cc, b, a) = (dd, cc, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, cc, dd, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut o = [0; 20];
    for (i, x) in h.iter().enumerate() {
        o[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    o
}

/// Every object under `key`, anywhere below `j` (not looking inside matches).
pub fn all<'a>(j: &'a J, key: &str, out: &mut Vec<&'a J>) {
    match j {
        J::Obj(o) => o.iter().for_each(|(k, v)| {
            if k == key {
                out.push(v)
            } else {
                all(v, key, out)
            }
        }),
        J::Arr(a) => a.iter().for_each(|v| all(v, key, out)),
        _ => {}
    }
}
pub fn first<'a>(j: &'a J, key: &str) -> &'a J {
    let mut v = Vec::new();
    all(j, key, &mut v);
    v.first().copied().unwrap_or(&J::Null)
}
fn text(j: &J) -> String {
    j.get("runs")
        .arr()
        .iter()
        .map(|r| r.get("text").str())
        .collect()
}

/// A song (`id`) or something to open (`open`: album, playlist, artist) as JSON.
pub fn item(j: &J) -> Option<String> {
    let (r, two) = match j.get("musicTwoRowItemRenderer") {
        r @ J::Obj(_) => (r, true),
        _ => (j.get("musicResponsiveListItemRenderer"), false),
    };
    let col = |i: usize| {
        text(
            r.get("flexColumns")
                .arr()
                .get(i)
                .unwrap_or(&J::Null)
                .get("musicResponsiveListItemFlexColumnRenderer")
                .get("text"),
        )
    };
    let (title, by) = if two {
        (text(r.get("title")), text(r.get("subtitle")))
    } else {
        (col(0), col(1))
    };
    let nav = r.get("navigationEndpoint");
    let open = nav.get("browseEndpoint").get("browseId").str();
    let id = [
        r.get("playlistItemData").get("videoId"),
        nav.get("watchEndpoint").get("videoId"),
        first(r, "watchEndpoint").get("videoId"),
    ]
    .into_iter()
    .map(J::str)
    .find(|i| crate::video_id(i));
    let (k, v) = match id {
        _ if !open.is_empty() => ("open", open),
        Some(i) => ("id", i),
        None => return None,
    };
    let art = first(r, "thumbnails")
        .arr()
        .last()
        .map_or("", |t| t.get("url").str());
    let by = by
        .trim_start_matches("Song • ")
        .trim_start_matches("Video • ");
    Some(format!(
        "{{\"{k}\":{},\"title\":{},\"by\":{},\"art\":{}}}",
        q(v),
        q(&title),
        q(by),
        q(art)
    ))
}

/// The home feed's shelves: `{"title":..,"items":[..]}` each.
pub fn shelves(j: &J) -> Vec<String> {
    let mut s = Vec::new();
    all(j, "musicCarouselShelfRenderer", &mut s);
    s.iter()
        .filter_map(|s| {
            let items: Vec<String> = s.get("contents").arr().iter().filter_map(item).collect();
            let title = text(first(s.get("header"), "title"));
            (!items.is_empty()).then(|| {
                format!(
                    "{{\"title\":{},\"items\":[{}]}}",
                    q(&title),
                    items.join(",")
                )
            })
        })
        .collect()
}

/// The token for a page's next page, if it has one.
pub fn more(j: &J) -> Option<&str> {
    let t = first(j, "nextContinuationData").get("continuation").str();
    Some(t).filter(|t| !t.is_empty())
}

/// Signed in, by InnerTube's own account: its tracking params say so.
pub fn signed_in(raw: &str) -> bool {
    raw.contains(r#""key":"logged_in","value":"1""#)
}
