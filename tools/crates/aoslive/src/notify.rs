//! Desktop notifications. aoslive is the session's notification server
//! (`org.freedesktop.Notifications`, spec 1.2): a notification shows as a card
//! for a few seconds, then waits in the notification center. The center, the
//! bar and the companion app reach it as `org.agentos.Live`.

use crate::art::{self, Art};
use aosblue::dbus::{Arg, Bus, Msg, Val};
use std::time::{Duration, Instant, SystemTime};

pub const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
pub const LIVE: &str = "org.agentos.Live";
pub const LPATH: &str = "/org/agentos/Live";
/// The center keeps this many; the oldest go first.
const KEEP: usize = 50;
/// A card stays this long when the sender leaves it to the server.
const SHOW: Duration = Duration::from_secs(6);
/// At most this many notification cards at once outside the center.
pub const POPUPS: usize = 4;

pub struct Note {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// An icon file as a `file://` URL for the art loader, or empty.
    pub icon: String,
    /// Pixels the sender sent inline (`image-data`), already squared.
    pub image: Option<Art>,
    /// (key, label); "default" is a click on the card.
    pub actions: Vec<(String, String)>,
    pub critical: bool,
    pub at: SystemTime,
    /// Shown as a card: until then, or until dismissed when None.
    pub popup: Option<Option<Instant>>,
    /// Gone from the center once its card goes.
    pub transient: bool,
    pub resident: bool,
}

#[derive(Default)]
pub struct Notes {
    pub list: Vec<Note>,
    next: u32,
    pub unread: usize,
    pub center: bool,
}

/// Why a notification closed (spec): expired, dismissed, closed by the sender.
const EXPIRED: u32 = 1;
const DISMISSED: u32 = 2;
const CLOSED: u32 = 3;

impl Notes {
    /// The popups, oldest first so a card never jumps under the pointer.
    pub fn popups(&self) -> impl Iterator<Item = &Note> {
        let n = self.list.iter().filter(|n| n.popup.is_some()).count();
        self.list
            .iter()
            .filter(|n| n.popup.is_some())
            .skip(n.saturating_sub(POPUPS))
    }

    /// When the next card expires.
    pub fn deadline(&self, now: Instant) -> Option<Duration> {
        self.list
            .iter()
            .filter_map(|n| n.popup.flatten())
            .min()
            .map(|t| t.saturating_duration_since(now))
    }

    /// Expire cards. True when any went.
    pub fn tick(&mut self, bus: &mut Bus, now: Instant) -> bool {
        let (mut any, mut gone) = (false, Vec::new());
        for n in &mut self.list {
            if n.popup.flatten().is_some_and(|t| t <= now) {
                (n.popup, any) = (None, true);
                if n.transient {
                    gone.push(n.id);
                }
            }
        }
        for id in gone {
            self.close(bus, id, EXPIRED);
        }
        any
    }

    pub fn toggle(&mut self) {
        self.center = !self.center;
        if self.center {
            self.unread = 0;
        }
    }

    fn close(&mut self, bus: &mut Bus, id: u32, why: u32) -> bool {
        let Some(i) = self.list.iter().position(|n| n.id == id) else {
            return false;
        };
        self.list.remove(i);
        self.unread = self.unread.min(self.list.len());
        let _ = bus.signal(
            PATH,
            NAME,
            "NotificationClosed",
            &[Arg::U32(id), Arg::U32(why)],
        );
        true
    }

    /// Dismiss one notification, or every one when `id` is 0.
    pub fn dismiss(&mut self, bus: &mut Bus, id: u32) {
        let ids: Vec<u32> = if id == 0 {
            self.list.iter().map(|n| n.id).collect()
        } else {
            vec![id]
        };
        for id in ids {
            self.close(bus, id, DISMISSED);
        }
    }

    /// Run an action (a click on the card runs "default"), then dismiss it.
    pub fn invoke(&mut self, bus: &mut Bus, id: u32, key: &str) {
        let Some(n) = self.list.iter().find(|n| n.id == id) else {
            return;
        };
        if n.actions.iter().any(|a| a.0 == key) {
            let _ = bus.signal(PATH, NAME, "ActionInvoked", &[Arg::U32(id), Arg::Str(key)]);
        }
        if !n.resident {
            self.close(bus, id, DISMISSED);
        }
    }

    /// Answer a call to the notification server. Some(changed) when it was one.
    pub fn handle(&mut self, bus: &mut Bus, m: &Msg, fullscreen: bool) -> Option<bool> {
        if m.path != PATH {
            return None;
        }
        let _ = match m.member.as_str() {
            "GetCapabilities" => bus.reply(
                m,
                &[Arg::Strs(&[
                    "actions",
                    "body",
                    "icon-static",
                    "persistence",
                ])],
            ),
            "GetServerInformation" => bus.reply(
                m,
                &[
                    Arg::Str("Agent OS"),
                    Arg::Str("Agent OS"),
                    Arg::Str(env!("CARGO_PKG_VERSION")),
                    Arg::Str("1.2"),
                ],
            ),
            "Notify" => {
                let id = self.notify(m, fullscreen);
                let _ = bus.reply(m, &[Arg::U32(id)]);
                return Some(true);
            }
            "CloseNotification" => {
                let id = m.arg(0).int().unwrap_or(0) as u32;
                let c = self.close(bus, id, CLOSED);
                let _ = bus.reply(m, &[]);
                return Some(c);
            }
            _ => bus.error(m, "org.freedesktop.DBus.Error.UnknownMethod"),
        };
        Some(false)
    }

    fn notify(&mut self, m: &Msg, fullscreen: bool) -> u32 {
        let s = |i| m.arg(i).str().unwrap_or_default().to_owned();
        let hints: Vec<(&str, &Val)> = m.arg(6).dict().collect();
        let hint = |k: &str| hints.iter().find(|h| h.0 == k).map(|h| h.1);
        let critical = hint("urgency").and_then(Val::int) == Some(2);
        let actions = m
            .arg(5)
            .arr()
            .chunks(2)
            .filter_map(|a| Some((a.first()?.str()?.into(), a.get(1)?.str()?.into())))
            .collect();
        let timeout = m.arg(7).int().unwrap_or(-1);
        let now = Instant::now();
        let until = match timeout {
            0 => None,
            t if t > 0 => Some(now + Duration::from_millis(t as u64)),
            _ if critical => None,
            _ => Some(now + SHOW),
        };
        let image = ["image-data", "image_data", "icon_data"]
            .iter()
            .find_map(|k| image(hint(k)?));
        let icon = ["image-path", "image_path"]
            .iter()
            .find_map(|k| hint(k)?.str())
            .map(str::to_owned)
            .into_iter()
            .chain([
                s(2),
                hint("desktop-entry")
                    .and_then(Val::str)
                    .unwrap_or_default()
                    .into(),
            ])
            .find_map(|i| icon(&i))
            .unwrap_or_default();
        let replaces = m.arg(1).int().unwrap_or(0) as u32;
        let id = if replaces != 0 && self.list.iter().any(|n| n.id == replaces) {
            replaces
        } else {
            self.next = self.next.wrapping_add(1).max(1);
            self.next
        };
        let note = Note {
            id,
            app: s(0),
            summary: plain(&s(3)),
            body: plain(&s(4)),
            icon,
            image,
            actions,
            critical,
            at: SystemTime::now(),
            // While a game is fullscreen nothing pops up: it waits in the center.
            popup: (!fullscreen || critical).then_some(until),
            transient: hint("transient").and_then(Val::bool) == Some(true),
            resident: hint("resident").and_then(Val::bool) == Some(true),
        };
        match self.list.iter_mut().find(|n| n.id == id) {
            Some(n) => *n = note,
            None => {
                self.list.push(note);
                if !self.center {
                    self.unread += 1;
                }
                if self.list.len() > KEEP {
                    self.list.remove(0);
                }
            }
        }
        id
    }

    /// The center's list for the companion app: newest first.
    pub fn json(&self) -> serde_json::Value {
        let notes: Vec<_> = self
            .list
            .iter()
            .rev()
            .map(|n| {
                serde_json::json!({
                    "id": n.id,
                    "app": n.app,
                    "summary": n.summary,
                    "body": n.body,
                    "at": n.at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                    "critical": n.critical,
                    "actions": n.actions,
                })
            })
            .collect();
        notes.into()
    }
}

/// The spec's `image-data`: (width, height, rowstride, alpha, bits, channels, bytes).
fn image(v: &Val) -> Option<Art> {
    let [w, h, stride, _, _, ch, data] = v.arr() else {
        return None;
    };
    let (w, h, stride, ch) = (
        w.int()? as usize,
        h.int()? as usize,
        stride.int()? as usize,
        ch.int()? as usize,
    );
    // From any sender: sane sizes only, and every row inside the data.
    let need = (h.checked_sub(1)?)
        .checked_mul(stride)?
        .checked_add(w.checked_mul(ch)?)?;
    if w > 4096 || h > 4096 || !(1..=4).contains(&ch) || stride < w * ch || data.arr().len() < need
    {
        return None;
    }
    let bytes: Vec<u8> = data
        .arr()
        .iter()
        .map(|b| b.int().unwrap_or(0) as u8)
        .collect();
    let rows: Vec<u8> = (0..h)
        .flat_map(|y| {
            bytes
                .get(y * stride..y * stride + w * ch)
                .unwrap_or_default()
        })
        .copied()
        .collect();
    art::square(&rows, w, h, ch)
}

/// An icon as a `file://` URL: a path, a URL, or a name in the icon theme
/// (PNG sizes of hicolor, then pixmaps; SVG-only icons get the monogram).
fn icon(i: &str) -> Option<String> {
    if i.is_empty() {
        return None;
    }
    if i.starts_with("file://") {
        return Some(i.into());
    }
    if i.starts_with('/') {
        return std::path::Path::new(i)
            .exists()
            .then(|| format!("file://{i}"));
    }
    ["256x256", "128x128", "96x96", "64x64", "48x48"]
        .iter()
        .map(|s| format!("/usr/share/icons/hicolor/{s}/apps/{i}.png"))
        .chain([format!("/usr/share/pixmaps/{i}.png")])
        .find(|p| std::path::Path::new(p).exists())
        .map(|p| format!("file://{p}"))
}

/// Body markup (`<b>`, `<a href>`, entities) as plain text on one line.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if tag => {}
            '\n' | '\r' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn plain_text() {
    assert_eq!(plain("<b>Hi</b>\nthere &amp; <i>you</i>"), "Hi there & you");
    assert_eq!(plain("a &lt;b&gt;"), "a <b>");
}
