//! The screen-cast portal (org.freedesktop.portal.ScreenCast): you pick a
//! screen or window once, the portal hands back a PipeWire stream of it. The
//! restore token it gives is kept so the next session skips the picker
//! (`aoscast pick` forgets it).

use gio::glib::{self, Variant, VariantDict, variant::ObjectPath};
use gio::prelude::*;
use std::cell::RefCell;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::rc::Rc;

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";

/// An open screen-cast: the PipeWire remote and the stream's node on it.
/// Dropping it ends the portal session (the screen-share indicator goes off).
pub struct Screen {
    pub fd: OwnedFd,
    pub node: u32,
    /// The screen or window's size, as the portal reports it.
    pub size: Option<(u32, u32)>,
    session: String,
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let Ok(c) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
            let _ = c.call_sync(
                Some(DEST),
                &self.session,
                "org.freedesktop.portal.Session",
                "Close",
                None,
                None,
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE,
            );
        }
    }
}

/// Where the restore token lives.
pub fn token_file() -> PathBuf {
    crate::home().join(".local/state/agent-os/cast-token")
}

/// Ask the portal for a stream. Blocks while the picker is up, so it runs on
/// its own thread with its own main context.
pub fn open() -> Result<Screen, String> {
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| session(&ctx))
        .map_err(|e| e.to_string())?
}

fn session(ctx: &glib::MainContext) -> Result<Screen, String> {
    let c = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|e| format!("no session bus: {e}"))?;
    let err = |e: glib::Error| format!("screen-cast portal: {}", e.message());
    let opts = |pairs: &[(&str, Variant)]| {
        let d = VariantDict::new(None);
        for (k, v) in pairs {
            d.insert_value(k, v);
        }
        d.end()
    };

    let r = request(ctx, &c, "CreateSession", |t| {
        vec![opts(&[
            ("handle_token", t.to_variant()),
            ("session_handle_token", "aoscast".to_variant()),
        ])]
    })?;
    let session: String = r
        .lookup("session_handle")
        .ok()
        .flatten()
        .ok_or("screen-cast portal: no session")?;
    let path = ObjectPath::try_from(session.clone()).map_err(|e| e.to_string())?;

    let token = std::fs::read_to_string(token_file()).unwrap_or_default();
    request(ctx, &c, "SelectSources", |t| {
        let mut o = vec![
            ("handle_token", t.to_variant()),
            // Monitors and windows; the cursor drawn into the frames; remember
            // the choice until it is revoked.
            ("types", 3u32.to_variant()),
            ("cursor_mode", 2u32.to_variant()),
            ("persist_mode", 2u32.to_variant()),
        ];
        if !token.trim().is_empty() {
            o.push(("restore_token", token.trim().to_variant()));
        }
        vec![path.to_variant(), opts(&o)]
    })?;

    let r = request(ctx, &c, "Start", |t| {
        vec![
            path.to_variant(),
            "".to_variant(),
            opts(&[("handle_token", t.to_variant())]),
        ]
    })?;
    if let Ok(Some(t)) = r.lookup::<String>("restore_token") {
        let f = token_file();
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(&f));
        let _ = std::fs::write(f, t);
    }
    let stream = r
        .lookup_value("streams", None)
        .filter(|s| s.n_children() > 0)
        .map(|s| s.child_value(0))
        .ok_or("screen-cast portal: no stream")?;
    let node = stream
        .child_value(0)
        .get::<u32>()
        .ok_or("screen-cast portal: no stream")?;
    let size = VariantDict::new(Some(&stream.child_value(1)))
        .lookup::<(i32, i32)>("size")
        .ok()
        .flatten()
        .filter(|&(w, h)| w > 0 && h > 0)
        .map(|(w, h)| (w as u32, h as u32));

    let args = Variant::tuple_from_iter([path.to_variant(), opts(&[])]);
    let (v, fds) = c
        .call_with_unix_fd_list_sync(
            Some(DEST),
            PATH,
            CAST,
            "OpenPipeWireRemote",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            None::<&gio::UnixFDList>,
            gio::Cancellable::NONE,
        )
        .map_err(err)?;
    let i = v
        .child_value(0)
        .get::<glib::variant::Handle>()
        .ok_or("screen-cast portal: no PipeWire remote")?;
    let fd = fds
        .ok_or("screen-cast portal: no PipeWire remote")?
        .get(i.0)
        .map_err(err)?;
    Ok(Screen {
        fd,
        node,
        size,
        session,
    })
}

/// One portal request: call `method` with the arguments `args(token)` builds,
/// then wait for its Response. A non-zero response (cancelled, denied) is an error.
fn request(
    ctx: &glib::MainContext,
    c: &gio::DBusConnection,
    method: &str,
    args: impl FnOnce(&str) -> Vec<Variant>,
) -> Result<VariantDict, String> {
    let t = format!("aoscast{}", glib::random_int());
    let me = c.unique_name().unwrap_or_default();
    let req = format!(
        "{PATH}/request/{}/{t}",
        me.trim_start_matches(':').replace('.', "_")
    );
    let out: Rc<RefCell<Option<(u32, Variant)>>> = Rc::default();
    let o = out.clone();
    #[allow(deprecated)] // the newer guard API needs GLib 2.84
    let sub = c.signal_subscribe(
        Some(DEST),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&req),
        None,
        gio::DBusSignalFlags::NO_MATCH_RULE,
        move |_, _, _, _, _, p| {
            if let Some(code) = p.child_value(0).get::<u32>() {
                *o.borrow_mut() = Some((code, p.child_value(1)));
            }
        },
    );
    // NO_MATCH_RULE above: add the rule ourselves, before the call, so the
    // response can't race past it.
    let rule = format!("type='signal',interface='org.freedesktop.portal.Request',path='{req}'");
    let _ = c.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "AddMatch",
        Some(&(rule.as_str(),).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
    );
    let call = c.call_sync(
        Some(DEST),
        PATH,
        CAST,
        method,
        Some(&Variant::tuple_from_iter(args(&t))),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
    );
    if call.is_ok() {
        while out.borrow().is_none() {
            ctx.iteration(true);
        }
    }
    #[allow(deprecated)]
    c.signal_unsubscribe(sub);
    let _ = c.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RemoveMatch",
        Some(&(rule.as_str(),).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
    );
    call.map_err(|e| format!("screen-cast portal: {}", e.message()))?;
    match out.take() {
        Some((0, r)) => Ok(VariantDict::new(Some(&r))),
        Some((1, _)) => Err("screen picking was cancelled".into()),
        _ => Err("the screen-cast portal said no".into()),
    }
}
