//! `glance`: floating live activities for Agent OS.
//!
//! Cards that show what is playing (any MPRIS player, and a phone streaming
//! over Bluetooth), desktop notifications (it is the session's notification
//! server, with a notification center), and what each AI agent session is
//! doing, with its permission requests. Drag them anywhere; the spot is
//! remembered. They hide while the focused window is fullscreen.
//!
//! One single-threaded process blocked in poll(2). With nothing to show it
//! holds only its two D-Bus sockets: no Wayland connection, no font, no
//! timer. The cards (and the Hyprland socket) exist only while there is an
//! activity, and the surface only while no window is fullscreen.

mod agent;
mod art;
use ink::draw;
mod hook;
mod hypr;
mod media;
mod notify;
use ink::theme;
mod ui;

use std::process::ExitCode;
use std::time::Instant;

use ab_glyph::FontVec;
use agent::Agents;
use pair::dbus::{Arg, Bus, CALL, ERROR, Msg};
use media::{Media, Player, Src};
use notify::{LIVE, LPATH, NAME, Notes};
use ui::{Card, Hit};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay_client_toolkit::reexports::protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;
use smithay_client_toolkit::reexports::client::{
    Connection, EventQueue, Proxy, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec,
            ThemedPointer,
        },
        relative_pointer::{RelativeMotionEvent, RelativePointerHandler, RelativePointerState},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
usage: glance [play-pause | next | previous | center | cards [on|off] | hook | --status | --preview FILE.ppm [ART] | --version]

Agent OS live activities: what is playing, notifications and AI agent sessions,
as cards you can drag anywhere.
  play-pause, next, previous
                   control the player that last started (media keys)
  center           open or close the notification center
  cards [on|off]   show or hide the cards of players and agent sessions (no
                   argument: switch); hidden, they stay in the notification
                   center and the bar, and a permission request still shows
  hook AGENT       report an agent's hook event (JSON on stdin; AGENT: claude, codex, gemini)
  --status         list the players it sees, then exit
  --preview FILE [ART]
                   render sample cards to a PPM image (no Wayland needed),
                   the first with ART (a PNG or JPEG) as its cover
";

fn main() -> ExitCode {
    ink::log_panics("glance");
    let mut args = std::env::args().skip(1);
    let r = match args.next().as_deref() {
        None => run(),
        Some(c @ ("--status" | "play-pause" | "next" | "previous")) => status(c),
        Some("center") => center(),
        Some("cards") => cards_set(args.next().as_deref()),
        // A hook never fails its agent: without a bus there is nothing to report.
        Some("hook") => {
            let _ = hook::run(&args.next().unwrap_or_else(|| "claude".into()));
            Ok(())
        }
        Some("--preview") => {
            let out = args.next().unwrap_or_else(|| "glance.ppm".into());
            preview(&out, args.next())
        }
        Some("-V" | "--version") => {
            println!("glance {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(_) => {
            print!("{HELP}");
            Ok(())
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            ink::journal("glance", 3, &e.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Where the cards sit: margins from the top-right corner, in logical px.
fn pos_file() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    std::env::var_os("XDG_STATE_HOME")
        .map_or_else(
            || std::path::Path::new(&home).join(".local/state"),
            Into::into,
        )
        .join("glance/pos")
}

/// The default top margin: below the bar (34 px) and a gap, so cards never
/// cover the bar's bell and clock until dragged there.
const TOP: i32 = 46;

fn load_pos() -> (i32, i32) {
    std::fs::read_to_string(pos_file())
        .ok()
        .and_then(|s| {
            let mut n = s.split_whitespace().map(str::parse);
            Some((n.next()?.ok()?, n.next()?.ok()?))
        })
        .unwrap_or((TOP, 12))
}

/// Present when the player and agent session cards are hidden (`glance cards`,
/// Dial, the companion app).
fn cards_off() -> std::path::PathBuf {
    std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
        .join(".config/agent-os/cards-off")
}

/// `glance cards [on|off]`: the running glance sees the file come or go.
fn cards_set(to: Option<&str>) -> Res<()> {
    let p = cards_off();
    let on = match to {
        Some("on") => true,
        Some("off") => false,
        None => p.exists(),
        Some(o) => return Err(format!("cards: {o}: on or off").into()),
    };
    if on {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    } else {
        std::fs::write(&p, "")?;
    }
    Ok(())
}

fn run() -> Res<()> {
    let mut media = Media::default();
    let mut session = Bus::session().ok();
    let mut system = Bus::system().ok();
    let (mut notes, mut agents) = (Notes::default(), Agents::default());
    if let Some(b) = session.as_mut() {
        // One glance per session: the second one leaves.
        if !own(b, LIVE)? {
            return Ok(());
        }
        if !own(b, NAME)? {
            eprintln!("glance: another notification server owns {NAME}");
        }
        media.start_session(b)?;
    }
    if let Some(b) = system.as_mut() {
        let _ = media.start_system(b);
    }
    if session.is_none() && system.is_none() {
        return Err("no D-Bus session or system bus".into());
    }
    let mut hypr: Option<hypr::Hypr> = None;
    let mut full = false;
    let mut ui: Option<(EventQueue<App>, App)> = None;
    let mut font: Option<FontVec> = None;
    let mut arts = art::Arts::new()?;
    let watch = ink::ThemeWatch::new()?;
    let mut status = String::new();
    let mut hidden = cards_off().exists();

    loop {
        let now = Instant::now();
        let fit = ui.as_ref().map_or(8, |u| u.1.fit());
        let scroll = ui.as_ref().map_or(0, |u| u.1.scroll);
        let (cards, total) = cards(&media, &notes, &agents, now, fit, scroll, hidden);
        let want = !cards.is_empty() || notes.center;
        // Hyprland is only asked about fullscreen while there is something
        // to show; the surface exists only when it may be seen.
        if want && hypr.is_none() {
            hypr = hypr::Hypr::connect();
            full = hypr.as_ref().is_some_and(hypr::Hypr::fullscreen);
        } else if !want {
            hypr = None;
        }
        if want && !full && ui.is_none() {
            match App::open(&mut font) {
                Ok(u) => ui = Some(u),
                Err(e) => eprintln!("glance: {e}"),
            }
        } else if (!want || full || ui.as_ref().is_some_and(|u| u.1.closed))
            && let Some((_, app)) = ui.take()
        {
            // Keep the face for the next time the cards open: no fontconfig again.
            font = Some(app.font);
        }

        let mut acts = Vec::new();
        if let Some((q, app)) = ui.as_mut() {
            q.dispatch_pending(app)?;
            // One commit per batch of motion, not one per event.
            if std::mem::take(&mut app.moved) {
                app.layer.commit();
            }
            app.scroll = app.scroll.min(total.saturating_sub(app.fit()));
            acts.extend(app.cmds.drain(..).filter_map(|h| act(&cards, h)));
            arts.want(cards.iter().filter_map(|c| match c {
                Card::Play(p) => Some(p.art.as_str()),
                Card::Note(n) => Some(n.icon.as_str()),
                Card::Agent(_) => None,
            }));
            app.draw(&cards, notes.center, !notes.list.is_empty(), now, &arts);
            app.pulse(&q.handle());
            q.flush()?;
        }
        let wait = [
            ui.as_ref().and_then(|_| media.deadline(now)),
            notes.deadline(now),
            agents.deadline(now),
        ]
        .into_iter()
        .flatten()
        .min();
        // An agent at work: its trace's next step. Not a redraw of the cards.
        let beat = ui
            .as_ref()
            .filter(|u| !u.1.live.is_empty() && u.1.shown && ink::beats())
            .map(|u| ink::PULSE_FRAME.saturating_sub(u.1.beat.elapsed()));
        drop(cards);
        let mut changed = false;
        for a in acts {
            changed = true;
            match (a, session.as_mut()) {
                (Act::Media(p, c), s) => {
                    if let Some(p) = media.players.iter().find(|q| q.src == p.0 && q.id == p.1) {
                        media.command(s, system.as_mut(), p, c);
                    }
                }
                (Act::Dismiss(id), Some(b)) => notes.dismiss(b, id),
                (Act::Invoke(id, k), Some(b)) => notes.invoke(b, id, &k),
                (Act::Answer(id, yes), Some(b)) => {
                    agents.answer(b, id, yes);
                }
                _ => {}
            }
        }

        let guard = match ui.as_ref() {
            Some((q, _)) => match q.prepare_read() {
                Some(g) => Some(g),
                None => continue,
            },
            None => None,
        };
        let (rs, ry, rh, rw, ra, th) = {
            let wl_fd = guard.as_ref().map(|g| g.connection_fd());
            let mut fds = Vec::with_capacity(6);
            let mut idx = [usize::MAX; 4];
            fds.push(PollFd::new(&arts.wake, PollFlags::IN));
            fds.push(PollFd::new(&watch, PollFlags::IN));
            if let Some(b) = &session {
                idx[0] = fds.len();
                fds.push(PollFd::new(b, PollFlags::IN));
            }
            if let Some(b) = &system {
                idx[1] = fds.len();
                fds.push(PollFd::new(b, PollFlags::IN));
            }
            if let Some(h) = &hypr {
                idx[2] = fds.len();
                fds.push(PollFd::new(h, PollFlags::IN));
            }
            if let Some(fd) = &wl_fd {
                idx[3] = fds.len();
                fds.push(PollFd::new(fd, PollFlags::IN));
            }
            let ts = wait.into_iter().chain(beat).min().map(|d| Timespec {
                tv_sec: d.as_secs() as _,
                tv_nsec: d.subsec_nanos().max(1_000_000) as _,
            });
            // News from this pass (a click) is drawn before sleeping.
            let ts = if changed {
                Some(Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                })
            } else {
                ts
            };
            match poll(&mut fds, ts.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            let r = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
            (r(idx[0]), r(idx[1]), r(idx[2]), r(idx[3]), r(0), r(1))
        };
        if th && watch.fired() {
            let h = cards_off().exists();
            changed |= h != hidden;
            hidden = h;
            if let Some((_, a)) = ui.as_mut() {
                a.theme = theme::Theme::load();
                a.dirty = true;
            }
        }
        if let Some(g) = guard {
            if rw {
                if let Err(e) = g.read() {
                    use smithay_client_toolkit::reexports::client::backend::WaylandError;
                    if !matches!(&e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock)
                    {
                        // The compositor went away; try again on the next activity.
                        eprintln!("glance: wayland: {e}");
                        ui = None;
                    }
                }
            } else {
                drop(g);
            }
        }
        changed |= ra && arts.collect();
        for (ready, bus, src) in [(rs, &mut session, Src::Mpris), (ry, &mut system, Src::Bt)] {
            if !ready {
                continue;
            }
            let Some(b) = bus.as_mut() else { continue };
            match b.read() {
                Ok(msgs) => {
                    for m in msgs {
                        if src == Src::Mpris {
                            let r = match m.member.as_str() {
                                // Only a notification needs to know about a game.
                                "Notify" if m.kind == CALL => {
                                    let f = hypr.as_ref().map_or_else(
                                        || hypr::Hypr::connect().is_some_and(|h| h.fullscreen()),
                                        |_| full,
                                    );
                                    notes.handle(b, &m, f)
                                }
                                _ if m.kind == CALL => notes.handle(b, &m, false),
                                _ => None,
                            }
                            .or_else(|| agents.handle(b, &m))
                            .or_else(|| live(b, &m, &mut notes, &mut agents, hidden));
                            if let Some(c) = r {
                                changed |= c;
                                continue;
                            }
                        }
                        changed |= media.handle(src, b, &m);
                    }
                }
                Err(_) if src == Src::Mpris => return Err("session bus closed".into()),
                Err(_) => {
                    // bluetoothd's bus went away (system bus restart): drop BT.
                    *bus = None;
                    media.players.retain(|p| p.src != Src::Bt);
                    changed = true;
                }
            }
        }
        if rh {
            match hypr.as_mut().map(hypr::Hypr::read) {
                Some(Some(true)) => full = hypr.as_ref().is_some_and(hypr::Hypr::fullscreen),
                Some(None) => (hypr, full) = (None, false),
                _ => {}
            }
        }
        let t = Instant::now();
        if let Some(b) = session.as_mut() {
            changed |= notes.tick(b, t);
        }
        // The bar and the companion app follow: a state file and a signal.
        let (working, asking) = agents.counts(t);
        let st = format!("{} {working} {asking}\n", notes.unread);
        if (changed || st != status)
            && let Some(b) = session.as_mut()
        {
            let _ = b.signal(LPATH, LIVE, "Changed", &[]);
        }
        if st != status {
            let _ = std::fs::write(status_file(), &st);
            status = st;
        }
        if let Some((_, app)) = ui.as_mut() {
            // Redraw on news, and on the timer for the progress bar.
            app.dirty |= changed || wait.is_some_and(|w| now.elapsed() >= w);
        }
    }
}

/// What the bar reads: "<unread notifications> <sessions working> <requests waiting>".
fn status_file() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()))
        .join("glance")
}

/// Take a well-known name; false when someone else has it.
fn own(b: &mut Bus, name: &str) -> Res<bool> {
    let dbus = "org.freedesktop.DBus";
    // 4: do not queue for it.
    let s = b.call(
        dbus,
        "/org/freedesktop/DBus",
        dbus,
        "RequestName",
        &[Arg::Str(name), Arg::U32(4)],
    )?;
    let r = b.wait(s)?;
    Ok(r.kind != ERROR && matches!(r.arg(0).int(), Some(1 | 4)))
}

/// The cards, top to bottom, and how many there are before the center's
/// scroll and fit: players, then agent sessions, then notifications
/// (the popups, oldest first; in the center every one, newest first).
/// `hidden`: outside the center, only notifications and permission requests.
#[allow(clippy::too_many_arguments)]
fn cards<'a>(
    media: &'a Media,
    notes: &'a Notes,
    agents: &'a Agents,
    now: Instant,
    fit: usize,
    scroll: usize,
    hidden: bool,
) -> (Vec<Card<'a>>, usize) {
    let all = !hidden || notes.center;
    let mut v: Vec<Card> = media
        .shown(now)
        .into_iter()
        .filter(|_| all)
        .map(Card::Play)
        .collect();
    v.extend(
        agents
            .shown(now)
            .filter(|a| all || a.ask.is_some())
            .map(Card::Agent),
    );
    if notes.center {
        v.extend(notes.list.iter().rev().map(Card::Note));
        let n = v.len();
        (v.into_iter().skip(scroll).take(fit).collect(), n)
    } else {
        v.extend(notes.popups().map(Card::Note));
        let n = v.len();
        (v, n)
    }
}

/// A click, resolved to what it acts on while the cards still borrow it.
enum Act {
    Media((Src, String), media::Cmd),
    Dismiss(u32),
    Invoke(u32, String),
    Answer(u32, bool),
}

fn act(cards: &[Card], h: Hit) -> Option<Act> {
    let card = |i: usize| cards.get(i);
    let play = |i, c| match card(i)? {
        Card::Play(p) => Some(Act::Media((p.src, p.id.clone()), c)),
        _ => None,
    };
    let note = |i| match card(i)? {
        Card::Note(n) => Some(*n),
        _ => None,
    };
    let ask = |i| match card(i)? {
        Card::Agent(a) => a.ask.as_ref().map(|a| a.id),
        _ => None,
    };
    Some(match h {
        Hit::Prev(i) => play(i, media::Cmd::Prev)?,
        Hit::Toggle(i) => play(i, media::Cmd::Toggle)?,
        Hit::Next(i) => play(i, media::Cmd::Next)?,
        Hit::Close(i) => Act::Dismiss(note(i)?.id),
        Hit::Open(i) => Act::Invoke(note(i)?.id, "default".into()),
        Hit::Action(i, k) => {
            let n = note(i)?;
            Act::Invoke(n.id, n.actions.get(k)?.0.clone())
        }
        Hit::Allow(i) => Act::Answer(ask(i)?, true),
        Hit::Deny(i) => Act::Answer(ask(i)?, false),
        Hit::Clear => Act::Dismiss(0),
    })
}

/// `org.agentos.Live` for the bar, the keyboard and the companion app:
/// Center(), List() -> JSON, Dismiss(id; 0 = all), Invoke(id, action).
fn live(
    b: &mut Bus,
    m: &Msg,
    notes: &mut Notes,
    agents: &mut Agents,
    hidden: bool,
) -> Option<bool> {
    if m.kind != CALL || m.path != LPATH {
        return None;
    }
    let id = m.arg(0).int().unwrap_or(0) as u32;
    match m.member.as_str() {
        "Center" => notes.toggle(),
        "Dismiss" => notes.dismiss(b, id),
        "Invoke" => notes.invoke(b, id, m.arg(1).str().unwrap_or("default")),
        "List" => {
            let j = serde_json::json!({
                "notes": notes.json(),
                "agents": agents.json(Instant::now()),
                "cards": !hidden,
            });
            let _ = b.reply(m, &[Arg::Str(&j.to_string())]);
            return Some(false);
        }
        _ => {
            let _ = b.error(m, "org.freedesktop.DBus.Error.UnknownMethod");
            return Some(false);
        }
    }
    let _ = b.reply(m, &[]);
    Some(true)
}

/// `glance center`: open or close the notification center.
fn center() -> Res<()> {
    let mut b = Bus::session()?;
    let s = b.call(LIVE, LPATH, LIVE, "Center", &[])?;
    let r = b.wait(s)?;
    if r.kind == ERROR {
        return Err("glance is not running".into());
    }
    Ok(())
}

/// Load every player (half a second at most), then list them or send a
/// command to the one that most recently started playing.
fn status(cmd: &str) -> Res<()> {
    let mut media = Media::default();
    let mut buses: Vec<(Src, Bus)> = Vec::new();
    for (src, bus) in [(Src::Mpris, Bus::session()), (Src::Bt, Bus::system())] {
        if let Ok(mut b) = bus {
            let _ = match src {
                Src::Mpris => media.start_session(&mut b),
                Src::Bt => media.start_system(&mut b),
            };
            buses.push((src, b));
        }
    }
    let end = Instant::now() + std::time::Duration::from_millis(500);
    while !media.settled() && Instant::now() < end {
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: 20_000_000,
        };
        let mut fds: Vec<_> = buses
            .iter()
            .map(|b| PollFd::new(&b.1, PollFlags::IN))
            .collect();
        let _ = poll(&mut fds, Some(&ts));
        drop(fds);
        for (src, b) in &mut buses {
            for m in b.read().unwrap_or_default() {
                media.handle(*src, b, &m);
            }
        }
    }
    let now = Instant::now();
    let c = match cmd {
        "play-pause" => media::Cmd::Toggle,
        "next" => media::Cmd::Next,
        "previous" => media::Cmd::Prev,
        _ => media::Cmd::Prev,
    };
    if cmd != "--status" {
        let top = media.top(now);
        let p = top.ok_or("nothing is playing")?;
        let (mut s, mut y) = (None, None);
        for (src, b) in buses {
            *if src == Src::Mpris { &mut s } else { &mut y } = Some(b);
        }
        media.command(s.as_mut(), y.as_mut(), p, c);
        return Ok(());
    }
    for p in &media.players {
        println!(
            "{:?} {} [{}] {} - {} ({}s/{}s){}",
            p.src,
            p.source,
            if p.playing { "playing" } else { "paused" },
            p.title,
            p.artist,
            p.position(now) / 1_000_000,
            p.len / 1_000_000,
            if p.shown(now) { " shown" } else { "" }
        );
    }
    Ok(())
}

/// A drag follows relative pointer motion, not surface-local positions:
/// those shift as the surface moves, and events already in flight when it
/// moves would count the same motion twice, making the cards jitter.
struct Grab {
    rel: ZwpRelativePointerV1,
    /// The cursor, in output coordinates, kept on the output like it.
    at: (f64, f64),
    /// Where the pointer grabbed the surface, surface-local.
    off: (f64, f64),
    /// It moved the cards; without that, letting go is a click.
    moved: bool,
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    output: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    pointer: Option<ThemedPointer>,
    relative: RelativePointerState,
    conn: Connection,

    theme: theme::Theme,
    font: FontVec,
    sc: ink::scale::Scale,
    /// Cards on screen and whether the center is open: the surface height.
    /// Cards shown, the center open, and the text scale (accessibility) they were sized for.
    n: (usize, bool, f32),
    /// Cards scrolled past at the top of the center.
    scroll: usize,
    configured: bool,
    dirty: bool,
    hits: Vec<(ui::Rect, ui::Hit)>,
    /// Pointer over the surface, surface-local.
    pointer_at: Option<(f32, f32)>,
    hover: Option<ui::Hit>,
    grab: Option<Grab>,
    /// Margins from the top and right edges: the saved spot.
    margin: (i32, i32),
    /// The top margin in use, raised from the saved one to keep the stack on screen.
    top: i32,
    /// Margins changed since the last commit.
    moved: bool,
    cmds: Vec<Hit>,
    closed: bool,
    /// The last full frame, and its traces of agents at work: between redraws
    /// only those move, drawn into it again once the compositor lets it go.
    last: Option<smithay_client_toolkit::shm::slot::Buffer>,
    live: Vec<draw::LiveTrace>,
    /// When the traces last moved.
    beat: Instant,
    /// The compositor showed the last trace step: false while a step waits unseen
    /// (locked or hidden), so the traces stop until the cards are on screen again.
    shown: bool,
    /// Trace steps so far, for [`ink::SEEN_EVERY`].
    steps: u32,
}

impl App {
    fn open(font: &mut Option<FontVec>) -> Res<(EventQueue<App>, App)> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init(&conn)?;
        let qh = queue.handle();
        let compositor = CompositorState::bind(&globals, &qh)?;
        let shm = Shm::bind(&globals, &qh)?;
        let surface = compositor.create_surface(&qh);
        // Top, not overlay: below fullscreen windows even before we hide.
        let layer = LayerShell::bind(&globals, &qh)?.create_layer_surface(
            &qh,
            surface,
            Layer::Top,
            Some("glance"),
            None,
        );
        let margin = load_pos();
        layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
        // Margins from the output's edges, not from below the bar's exclusive
        // zone, so a drag maps the cursor 1:1 and clamps to the real screen.
        layer.set_exclusive_zone(-1);
        layer.set_margin(margin.0, margin.1, 0, 0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(ui::W as u32, ui::H as u32);
        layer.commit();
        let sc = ink::scale::Scaler::bind(&globals, &qh).surface(layer.wl_surface(), &qh);
        let app = App {
            registry: RegistryState::new(&globals),
            seat: SeatState::new(&globals, &qh),
            output: OutputState::new(&globals, &qh),
            pool: SlotPool::new((ui::W * ui::height(4, false) * 4.0 * 4.0) as usize, &shm)?,
            compositor,
            shm,
            layer,
            pointer: None,
            relative: RelativePointerState::bind(&globals, &qh),
            conn,
            theme: theme::Theme::load(),
            font: font
                .take()
                .or_else(|| ink::font(""))
                .ok_or("no font found")?,
            sc,
            n: (1, false, 1.0),
            scroll: 0,
            configured: false,
            dirty: true,
            hits: Vec::new(),
            pointer_at: None,
            hover: None,
            grab: None,
            margin,
            top: margin.0,
            moved: false,
            cmds: Vec::new(),
            closed: false,
            last: None,
            live: Vec::new(),
            beat: Instant::now(),
            shown: true,
            steps: 0,
        };
        Ok((queue, app))
    }

    fn draw(&mut self, cards: &[Card], center: bool, notes: bool, now: Instant, arts: &art::Arts) {
        if !self.configured || !self.dirty {
            return;
        }
        let n = (cards.len(), center, ink::a11y::text());
        if n != self.n {
            self.n = n;
            self.layer
                .set_size(self.width() as u32, self.height() as u32);
            self.place();
            self.layer.commit();
            self.configured = false;
            return;
        }
        let s = self.sc.get();
        let (lw, lh) = (self.width() as i32, self.height() as i32);
        let (w, h) = self.sc.px(lw, lh);
        let Ok((buffer, buf)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            return;
        };
        let v = ui::View {
            cards,
            center,
            notes,
            now,
            t: &self.theme,
            font: &self.font,
            scale: s * self.n.2,
            pointer: self.pointer_at.filter(|_| self.grab.is_none()),
            arts,
            at: ink::pulse(),
        };
        (self.hits, self.live) = ui::paint(
            &mut draw::Canvas {
                buf,
                w: w as usize,
                h: h as usize,
            },
            &v,
        );
        (self.dirty, self.beat) = (false, Instant::now());
        let surface = self.layer.wl_surface();
        self.sc.set(surface, lw, lh);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
        self.last = Some(buffer);
    }

    /// Step the traces of agents at work, when due: only their pixels are drawn
    /// and sent. If the compositor still holds the last frame, draw it all.
    fn pulse(&mut self, qh: &QueueHandle<Self>) {
        if self.live.is_empty()
            || !self.shown
            || !ink::beats()
            || self.dirty
            || self.beat.elapsed() < ink::PULSE_FRAME
        {
            return;
        }
        self.beat = Instant::now();
        let Some(b) = &self.last else { return };
        let (w, h) = (b.stride() as usize / 4, b.height() as usize);
        let Some(buf) = b.canvas(&mut self.pool) else {
            self.dirty = true;
            return;
        };
        let mut c = draw::Canvas { buf, w, h };
        let at = ink::pulse();
        let surface = self.layer.wl_surface();
        for l in &self.live {
            l.step(&mut c, at);
            let (x, y, w, h) = l.px;
            surface.damage_buffer(x as i32, y as i32, w as i32, h as i32);
        }
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(ink::SEEN_EVERY) {
            surface.frame(
                qh,
                smithay_client_toolkit::compositor::FrameCallbackData(surface.clone()),
            );
            self.shown = false;
        }
        if b.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }

    fn height(&self) -> f32 {
        (ui::height(self.n.0, self.n.1) * self.n.2).round()
    }

    /// The surface's logical width: the layout's, at the text scale.
    fn width(&self) -> f32 {
        (ui::W * self.n.2).round()
    }

    /// How many cards the center shows below its header on this output.
    fn fit(&self) -> usize {
        let room =
            (self.output_size().1.min(4000.0) as f32 - (TOP * 2) as f32) / self.n.2 - ui::top(true);
        ((room + ui::GAP) / (ui::H + ui::GAP)).max(1.0) as usize
    }

    /// Keep the whole stack on screen: a stack that would run off the bottom
    /// rises; it settles back at the saved spot when it shrinks.
    fn place(&mut self) {
        let room = self.output_size().1.min(f64::from(i32::MAX)) as i32 - self.height() as i32;
        let top = self.margin.0.min(room).max(0);
        if top != self.top {
            self.top = top;
            self.layer.set_margin(top, self.margin.1, 0, 0);
        }
    }

    fn output_size(&self) -> (f64, f64) {
        self.output
            .outputs()
            .find_map(|o| self.output.info(&o)?.logical_size)
            .map_or((f64::MAX, f64::MAX), |(w, h)| (w.into(), h.into()))
    }

    /// Start a drag at surface-local (x, y).
    fn grab(&mut self, qh: &QueueHandle<Self>, x: f64, y: f64) {
        let Some(p) = &self.pointer else { return };
        let Ok(rel) = self.relative.get_relative_pointer(p.pointer(), qh) else {
            return;
        };
        let ow = self.output_size().0;
        let left = ow - f64::from(self.width()) - f64::from(self.margin.1);
        let at = (left + x, f64::from(self.top) + y);
        self.grab = Some(Grab {
            rel,
            at,
            off: (x, y),
            moved: false,
        });
        self.dirty = true;
        self.cursor(CursorIcon::Grabbing);
    }

    /// End a drag, remembering the spot; a press that never moved is a click.
    fn drop_grab(&mut self, click: bool) -> bool {
        let Some(g) = self.grab.take() else {
            return false;
        };
        g.rel.destroy();
        if g.moved {
            self.save();
        } else if click && let Some(i) = ui::card_at(g.off.1 as f32 / self.n.2, self.n.1) {
            self.cmds.push(Hit::Open(i));
        }
        true
    }

    /// Follow the cursor by `d`, the surface kept on screen.
    fn drag(&mut self, d: (f64, f64)) {
        let (ow, oh) = self.output_size();
        let (w, h) = (f64::from(self.width()), f64::from(self.height()));
        let Some(g) = &mut self.grab else { return };
        g.at = ((g.at.0 + d.0).clamp(0.0, ow), (g.at.1 + d.1).clamp(0.0, oh));
        let left = (g.at.0 - g.off.0).clamp(0.0, (ow - w).max(0.0));
        let top = (g.at.1 - g.off.1).clamp(0.0, (oh - h).max(0.0));
        let m = (top.round() as i32, (ow - w - left).round() as i32);
        if m != self.margin {
            g.moved = true;
            (self.margin, self.top) = (m, m.0);
            self.layer.set_margin(m.0, m.1, 0, 0);
            self.moved = true;
        }
    }

    fn save(&self) {
        let p = pos_file();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, format!("{} {}\n", self.margin.0, self.margin.1));
    }

    fn cursor(&self, icon: CursorIcon) {
        if let Some(p) = &self.pointer {
            let _ = p.set_cursor(&self.conn, icon);
        }
    }
}

/// Render sample cards to a PPM file, for checking the look.
fn preview(out: &str, art: Option<String>) -> Res<()> {
    let now = Instant::now();
    let p = |src, source: &str, title: &str, artist: &str, playing, pos: u64, len: u64| Player {
        src,
        id: String::new(),
        source: source.into(),
        title: title.into(),
        artist: artist.into(),
        playing,
        len: len * 1_000_000,
        pos: pos * 1_000_000,
        at: now,
        since: now,
        music: src == Src::Mpris,
        art: String::new(),
    };
    let a = p(
        Src::Mpris,
        "YouTube Music",
        "Neon Harbor (Extended Mix)",
        "Lumen Coast",
        true,
        84,
        247,
    );
    let b = p(Src::Bt, "Phone", "Afterglow", "Mira Vale", false, 61, 184);
    let mut a = a;
    let mut arts = art::Arts::new()?;
    if let Some(f) = art {
        a.art = f.clone();
        let img = art::decode(&std::fs::read(&f)?).ok_or("could not decode the art")?;
        arts.got.insert(f, Some(img));
    }
    let note = |id, app: &str, summary: &str, body: &str, actions: &[&str]| notify::Note {
        id,
        app: app.into(),
        summary: summary.into(),
        body: body.into(),
        icon: String::new(),
        image: None,
        actions: actions
            .chunks(2)
            .map(|a| (a[0].into(), a[1].into()))
            .collect(),
        critical: false,
        at: std::time::SystemTime::now(),
        popup: Some(None),
        transient: false,
        resident: false,
    };
    let agent = |project: &str, what: &str, state, ask: Option<(&str, &str)>| agent::Session {
        id: String::new(),
        agent: "claude".into(),
        project: project.into(),
        what: what.into(),
        state,
        ask: ask.map(|(tool, detail)| agent::Ask {
            id: 1,
            tool: tool.into(),
            detail: detail.into(),
            hook: String::new(),
        }),
        at: now,
    };
    let (n1, n2) = (
        note(
            1,
            "Calendar",
            "Design review in 10 minutes",
            "Studio B · with the platform team",
            &["snooze", "Snooze", "open", "Open"],
        ),
        note(
            2,
            "Downloads",
            "agent-os-v2026.12.14.iso",
            "Download finished · 1.2 GB",
            &[],
        ),
    );
    let (g1, g2) = (
        agent(
            "agent-os",
            "",
            agent::State::Working,
            Some(("Bash", "cargo build --release")),
        ),
        agent("website", "Editing hero.tsx", agent::State::Working, None),
    );
    let cards = [
        Card::Play(&a),
        Card::Agent(&g1),
        Card::Agent(&g2),
        Card::Note(&n1),
        Card::Note(&n2),
    ];
    let _ = b;
    let (t, s) = (theme::Theme::load(), 2.0);
    let font = ink::font("").ok_or("no font found")?;
    let (w, h) = (
        (ui::W * s) as usize,
        (ui::height(cards.len(), true) * s) as usize,
    );
    let mut buf = vec![0u8; w * h * 4];
    let v = ui::View {
        cards: &cards,
        center: true,
        notes: true,
        now,
        t: &t,
        font: &font,
        scale: s,
        // Over the calendar card: its actions show.
        pointer: Some((
            ui::W - 150.0,
            ui::top(true) + 3.0 * (ui::H + ui::GAP) + 30.0,
        )),
        arts: &arts,
        at: 0.0,
    };
    ui::paint(
        &mut draw::Canvas {
            buf: &mut buf,
            w,
            h,
        },
        &v,
    );
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for px in buf.as_chunks::<4>().0 {
        for k in [2, 1, 0] {
            ppm.push((px[k] as u16 + 0x60 * (255 - px[3] as u16) / 255).min(255) as u8);
        }
    }
    Ok(std::fs::write(out, ppm)?)
}

impl ink::scale::Scaled for App {
    fn rescaled(&mut self, _: &wl_surface::WlSurface) {
        self.dirty = true;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        f: i32,
    ) {
        self.sc.whole(f);
        self.dirty = true;
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.shown = true;
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        // Its output went away: reopen on the next loop.
        self.closed = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.configured = true;
        self.dirty = true;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat
                .get_pointer_with_theme::<_, ()>(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    surface,
                    ThemeSpec::default(),
                )
                .ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            p.pointer().release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            if ev.surface.id() != self.layer.wl_surface().id() {
                continue;
            }
            // In layout units; a drag (grab) keeps surface pixels.
            let (x, y) = (
                ev.position.0 as f32 / self.n.2,
                ev.position.1 as f32 / self.n.2,
            );
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if self.grab.is_some() {
                        continue;
                    }
                    let h = ui::hit(&self.hits, x, y);
                    // Controls appear per card, so redraw when the card under
                    // the pointer or the button under it changes.
                    let card = |p: Option<(f32, f32)>| p.and_then(|p| ui::card_at(p.1, self.n.1));
                    if h != self.hover || card(self.pointer_at) != card(Some((x, y))) {
                        self.dirty = true;
                        self.cursor(if h.is_some() {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Grab
                        });
                    }
                    self.hover = h;
                    self.pointer_at = Some((x, y));
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_at = None;
                    self.hover = None;
                    self.dirty = true;
                    self.drop_grab(false);
                }
                PointerEventKind::Axis { vertical, .. } if self.n.1 && vertical.absolute != 0.0 => {
                    self.scroll = if vertical.absolute > 0.0 {
                        self.scroll + 1
                    } else {
                        self.scroll.saturating_sub(1)
                    };
                    self.dirty = true;
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => match ui::hit(&self.hits, x, y) {
                    Some(h) => self.cmds.push(h),
                    None => self.grab(qh, ev.position.0, ev.position.1),
                },
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } if self.drop_grab(true) => {
                    self.dirty = true;
                    self.cursor(CursorIcon::Grab);
                }
                _ => {}
            }
        }
    }
}

impl RelativePointerHandler for App {
    fn relative_pointer_motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpRelativePointerV1,
        _: &wl_pointer::WlPointer,
        ev: RelativeMotionEvent,
    ) {
        self.drag(ev.delta);
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
