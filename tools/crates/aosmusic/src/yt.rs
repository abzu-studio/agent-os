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
    let sid = ["SAPISID", "__Secure-3PAPISID"].iter().find_map(|k| {
        jar.lines().find_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() == 7 && f[0].ends_with("youtube.com") && f[5] == *k).then(|| f[6].to_owned())
        })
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

/// A row or card: a song (`id`) or something to open (`open`: album,
/// playlist or artist). `by` and `dur` may be empty.
#[derive(Clone, Default)]
pub struct Item {
    pub id: String,
    pub open: String,
    pub title: String,
    pub by: String,
    pub art: String,
    pub dur: String,
    /// A song's own audio track, not a music video.
    pub song: bool,
}

impl Item {
    pub fn json(&self) -> String {
        let (k, v) = if self.open.is_empty() {
            ("id", &self.id)
        } else {
            ("open", &self.open)
        };
        format!(
            "{{\"{k}\":{},\"title\":{},\"by\":{},\"art\":{},\"dur\":{}}}",
            q(v),
            q(&self.title),
            q(&self.by),
            q(&self.art),
            q(&self.dur)
        )
    }
}

/// Renderers that are one song, album, playlist or artist.
const ROWS: [&str; 4] = [
    "musicResponsiveListItemRenderer",
    "musicTwoRowItemRenderer",
    "playlistPanelVideoRenderer",
    "musicCardShelfRenderer",
];

/// Every row below `j`, in page order (a top result's card, then its rows).
pub fn rows(j: &J) -> Vec<Item> {
    fn walk(j: &J, out: &mut Vec<Item>) {
        match j {
            J::Obj(o) => o
                .iter()
                .for_each(|(k, v)| match ROWS.iter().position(|r| r == k) {
                    Some(n) => {
                        out.extend(item(n, v));
                        if n == 3 {
                            walk(v.get("contents"), out)
                        }
                    }
                    // A song's music video, paired with it in a mix: one is enough.
                    None if k == "counterpart" => {}
                    None => walk(v, out),
                }),
            J::Arr(a) => a.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut v = Vec::new();
    walk(j, &mut v);
    v
}

fn clock_like(s: &str) -> bool {
    !s.is_empty() && s.contains(':') && s.bytes().all(|b| b.is_ascii_digit() || b == b':')
}

/// Album art at a size worth showing: Google's image host scales on request.
pub fn big(url: &str) -> String {
    match url.split_once("=w") {
        Some((u, _)) if url.contains("googleusercontent.com") => u.to_owned() + "=w544-h544-l90-rj",
        _ => url.to_owned(),
    }
}

/// One of ROWS (`kind` its index) as an Item.
fn item(kind: usize, r: &J) -> Option<Item> {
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
    let (title, by, nav) = match kind {
        0 => (col(0), col(1), r.get("navigationEndpoint")),
        2 => (
            text(r.get("title")),
            text(r.get("longBylineText")),
            r.get("navigationEndpoint"),
        ),
        3 => (
            text(r.get("title")),
            text(r.get("subtitle")),
            r.get("title")
                .get("runs")
                .arr()
                .first()
                .unwrap_or(&J::Null)
                .get("navigationEndpoint"),
        ),
        _ => (
            text(r.get("title")),
            text(r.get("subtitle")),
            r.get("navigationEndpoint"),
        ),
    };
    // "Song • Artist • Album • 3:21": the type goes for songs, the length moves out.
    let mut dur = [
        text(r.get("lengthText")),
        text(first(r.get("fixedColumns"), "text")),
    ]
    .into_iter()
    .find(|d| clock_like(d))
    .unwrap_or_default();
    let by: Vec<&str> = by
        .split(" • ")
        .filter(|p| {
            if clock_like(p) {
                dur = (*p).to_owned();
                return false;
            }
            !matches!(*p, "Song" | "Video" | "")
        })
        .collect();
    let open = nav.get("browseEndpoint").get("browseId").str();
    let id = [
        r.get("videoId"),
        r.get("playlistItemData").get("videoId"),
        nav.get("watchEndpoint").get("videoId"),
        first(r, "watchEndpoint").get("videoId"),
    ]
    .into_iter()
    .map(J::str)
    .find(|i| crate::video_id(i))
    .unwrap_or("");
    if open.is_empty() && id.is_empty() || title.is_empty() {
        return None;
    }
    // Podcasts, episodes, audiobooks and people's channels aren't music.
    let page = first(nav, "pageType").str();
    let kind = first(r, "musicVideoType").str();
    if ["MPSP", "MPED", "VLRDPN"]
        .iter()
        .any(|p| open.starts_with(p))
        || ["USER_CHANNEL", "PODCAST", "AUDIOBOOK"]
            .iter()
            .any(|p| page.contains(p))
        || kind.ends_with("PODCAST_EPISODE")
    {
        return None;
    }
    let art = first(r, "thumbnails")
        .arr()
        .last()
        .map_or("", |t| t.get("url").str());
    Some(Item {
        id: if open.is_empty() {
            id.into()
        } else {
            String::new()
        },
        open: open.into(),
        title,
        by: by.join(" • "),
        art: big(art),
        dur,
        song: open.is_empty() && kind.ends_with("_ATV"),
    })
}

/// A page's shelves (carousels and grids): `{"title":..,"items":[..]}` each.
pub fn shelves(j: &J) -> Vec<String> {
    let mut s = Vec::new();
    all(j, "musicCarouselShelfRenderer", &mut s);
    all(j, "gridRenderer", &mut s);
    s.iter()
        .filter_map(|s| {
            let items: Vec<String> = rows(s.get("contents"))
                .into_iter()
                .chain(rows(s.get("items")))
                .map(|i| i.json())
                .collect();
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

/// A list page's header: its title, art and artist.
pub fn header(j: &J) -> (String, String, String) {
    let h = [
        "musicResponsiveHeaderRenderer",
        "musicDetailHeaderRenderer",
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
    ]
    .iter()
    .map(|k| first(j, k))
    .find(|h| !matches!(h, J::Null))
    .unwrap_or(&J::Null);
    let art = first(h, "thumbnails")
        .arr()
        .last()
        .map_or(String::new(), |t| big(t.get("url").str()));
    (text(h.get("title")), art, text(h.get("straplineTextOne")))
}

/// The token for a page's next page, if it has one (either of InnerTube's
/// two ways of saying so).
pub fn more(j: &J) -> Option<&str> {
    [
        first(j, "nextContinuationData").get("continuation"),
        first(j, "nextRadioContinuationData").get("continuation"),
        first(j, "continuationCommand").get("token"),
    ]
    .into_iter()
    .map(J::str)
    .find(|t| !t.is_empty())
}

/// Lyrics from a song's `next` page: the browse id of its Lyrics tab.
pub fn lyrics_id(j: &J) -> Option<&str> {
    let mut b = Vec::new();
    all(j, "browseId", &mut b);
    b.into_iter().map(J::str).find(|b| b.starts_with("MPLYt"))
}

/// The plain lyrics on a lyrics page.
pub fn lyrics_text(j: &J) -> String {
    text(first(j, "musicDescriptionShelfRenderer").get("description"))
}

/// The best LRCLIB match for a song `dur` seconds long: synced lines
/// (`[[seconds,"line"],..]` JSON) or else plain text, as (synced, text).
pub fn lrclib(j: &J, dur: f64) -> (String, String) {
    let off = |c: &&&J| (c.get("duration").num().unwrap_or(0.0) - dur).abs() as u64;
    let c: Vec<&J> = j
        .arr()
        .iter()
        .filter(|c| !c.get("instrumental").truthy())
        .collect();
    // Synced within ten seconds of the song's length beats the closest plain one.
    let synced = c
        .iter()
        .filter(|c| !c.get("syncedLyrics").str().is_empty() && (dur == 0.0 || off(c) <= 10))
        .min_by_key(off);
    if let Some(s) = synced {
        let lrc = s.get("syncedLyrics").str();
        let off = lrc
            .split("[offset:")
            .nth(1)
            .and_then(|o| o.split(']').next()?.trim().parse::<f64>().ok())
            .map_or(0.0, |ms| ms / 1000.0);
        let mut lines: Vec<(f64, String)> = Vec::new();
        for l in lrc.lines() {
            let (mut rest, mut at) = (l.trim(), Vec::new());
            while let Some((t, r)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                let Some((m, s)) = t.split_once(':') else {
                    break;
                };
                let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>()) else {
                    break;
                };
                at.push((m * 60.0 + s - off).max(0.0));
                rest = r;
            }
            // Word-by-word stamps (<00:01.20>) go: the line is the unit here.
            let mut words = String::new();
            let mut tag = false;
            for c in rest.chars() {
                match c {
                    '<' => tag = true,
                    '>' if tag => tag = false,
                    c if !tag => words.push(c),
                    _ => {}
                }
            }
            let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
            lines.extend(at.into_iter().map(|t| (t, words.clone())));
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        let lines: Vec<String> = lines
            .iter()
            .map(|(t, w)| format!("[{t:.2},{}]", q(w)))
            .collect();
        return (format!("[{}]", lines.join(",")), String::new());
    }
    let plain = c
        .iter()
        .filter(|c| !c.get("plainLyrics").str().is_empty())
        .min_by_key(off)
        .map_or("", |c| c.get("plainLyrics").str());
    (String::new(), plain.into())
}

/// Signed in, by InnerTube's own account: its tracking params say so.
pub fn signed_in(raw: &str) -> bool {
    raw.contains(r#""key":"logged_in","value":"1""#)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_split_type_and_length() {
        let j = J::parse(r#"{"a":[{"musicResponsiveListItemRenderer":{
            "flexColumns":[
              {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"One More Time"}]}}},
              {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Song"},{"text":" • "},{"text":"Daft Punk"},{"text":" • "},{"text":"Discovery"},{"text":" • "},{"text":"5:21"}]}}}],
            "playlistItemData":{"videoId":"FGBhQbmPwH8"},
            "thumbnail":{"thumbnails":[{"url":"https://lh3.googleusercontent.com/x=w60-h60-l90-rj"}]}}},
          {"playlistPanelVideoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"Next"}]},
            "longBylineText":{"runs":[{"text":"Someone"}]},"lengthText":{"runs":[{"text":"3:01"}]}}},
          {"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Discovery"}]},"subtitle":{"runs":[{"text":"Album"}]},
            "navigationEndpoint":{"browseEndpoint":{"browseId":"MPREb_x"}}}},
          {"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"A show"}]},
            "navigationEndpoint":{"browseEndpoint":{"browseId":"MPSPPLx"}}}},
          {"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Someone"}]},
            "navigationEndpoint":{"browseEndpoint":{"browseId":"UCx","browseEndpointContextSupportedConfigs":
              {"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_USER_CHANNEL"}}}}}},
          {"playlistPanelVideoWrapperRenderer":{
            "primaryRenderer":{"playlistPanelVideoRenderer":{"videoId":"songsongson","title":{"runs":[{"text":"Song"}]}}},
            "counterpart":[{"counterpartRenderer":{"playlistPanelVideoRenderer":{"videoId":"videovideov","title":{"runs":[{"text":"Video"}]}}}}]}}]}"#)
        .unwrap();
        let r = rows(&j);
        assert_eq!(r.len(), 4);
        assert_eq!(r[3].id, "songsongson");
        assert_eq!(
            (r[0].id.as_str(), r[0].by.as_str(), r[0].dur.as_str()),
            ("FGBhQbmPwH8", "Daft Punk • Discovery", "5:21")
        );
        assert!(r[0].art.ends_with("=w544-h544-l90-rj"));
        assert_eq!(
            (r[1].id.as_str(), r[1].dur.as_str()),
            ("abcdefghijk", "3:01")
        );
        assert_eq!((r[2].open.as_str(), r[2].id.as_str()), ("MPREb_x", ""));
    }

    #[test]
    fn lrclib_prefers_synced_near_length() {
        let j = J::parse(r#"[
            {"duration":100,"instrumental":false,"plainLyrics":"far","syncedLyrics":"[00:01.00] far"},
            {"duration":201,"instrumental":false,"plainLyrics":"a\nb","syncedLyrics":"[00:01.50] a\n[01:02.25] b"}]"#)
        .unwrap();
        assert_eq!(
            lrclib(&j, 200.0),
            (r#"[[1.50,"a"],[62.25,"b"]]"#.into(), String::new())
        );
        let j = J::parse(r#"[{"duration":200,"instrumental":false,"syncedLyrics":
            "[ar:x]\n[offset:+500]\n[00:03.00][00:01.000]<00:01.00>la <00:01.50>la\n[00:02.00] b"}]"#)
        .unwrap();
        assert_eq!(
            lrclib(&j, 200.0).0,
            r#"[[0.50,"la la"],[1.50,"b"],[2.50,"la la"]]"#
        );
        let j = J::parse(r#"[{"duration":200,"instrumental":false,"plainLyrics":"just text"}]"#)
            .unwrap();
        assert_eq!(lrclib(&j, 200.0), (String::new(), "just text".into()));
    }
}
