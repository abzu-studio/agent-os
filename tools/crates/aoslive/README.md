# aoslive

Agent OS live activities: floating cards for what is playing, desktop
notifications and what each AI agent session is doing. Drag them anywhere;
the spot is remembered. They hide while the focused window is fullscreen and
come back when it isn't.

![aoslive preview](preview.png)

## Notifications

aoslive is the session's notification server (`org.freedesktop.Notifications`,
spec 1.2; it replaces dunst). A notification shows as a card for 6 seconds
(or the time the app asks for; critical ones stay), then waits in the
**notification center**: Super+N, the bell in [aosbar](../aosbar), or
`aoslive center` opens and closes it. The center lists every notification,
newest first (the last 50, kept in memory), with **Clear all**; the mouse
wheel scrolls it.

- Cards sit below the bar on the right. Dragged elsewhere, a stack that
  would run off the screen rises to fit, and returns when it shrinks.
- **Click** a card to open it (the app's default action) and dismiss it;
  **×** dismisses it. The app's other actions show as buttons on hover.
- **Icons:** the picture the app sends (`image-data`), an image path, or a
  PNG from the icon theme; otherwise the app's initial on the accent.
- **Games:** while a window is fullscreen nothing pops up. Notifications go
  straight to the center and the bell's dot says they arrived.
- Body markup is shown as plain text; `transient` notifications leave with
  their card; `resident` ones stay after an action.

## AI agent sessions

Every agent session on the machine reports what it is doing through hooks
its module installs system-wide. Each hook runs `aoslive hook <agent>`, a
~1 ms call that hands the event to the running aoslive over D-Bus and exits.

| Module | Hooks | Allow and Deny |
|---|---|---|
| `claude` | `/etc/claude-code/managed-settings.d/50-agent-os.json` | yes |
| `codex` | `/etc/codex/hooks.json` | yes |
| `gemini` | `/etc/gemini-cli/settings.json` | no (Gemini CLI has no hook to answer a request; its card says it is waiting) |

Another agent with hooks can report the same way: run `aoslive hook <id>`
(an id from `dotfiles/agents.txt`) with Claude Code's or Gemini CLI's event
JSON on stdin.

- **A card per session:** the project (its folder), and Working with the
  current step ("Editing main.rs", the shell command's description),
  Waiting for you, or Done with the agent's last line, under the agent's
  name. A done or waiting card stays 5 minutes. The bar shows how many
  sessions are at work beside your agent's spark.
- **Permission requests** turn the card yellow with the tool and its full
  command, and **Allow** and **Deny** buttons. Answer there, in the
  companion app's Activity tab, or in the agent itself: whichever comes
  first wins (the agent's own prompt shows at the same time), and the
  card clears when the request is settled anywhere.
  Without aoslive the hook answers nothing and the agent asks as usual.

## Now playing

- **What shows:** every MPRIS player on the session bus (aosmusic's YouTube
  Music, browsers, mpv) and a phone or tablet streaming to this PC over
  Bluetooth (BlueZ's AVRCP player: title, artist, length, position). Up to
  three cards, in order of arrival so a card never jumps under the pointer.
  A paused player stays for 5 minutes so it can be resumed, then its card
  goes.
- **Each card:** album art (from MPRIS `mpris:artUrl`; Bluetooth players
  and players without art get a drawn icon), source (app name, or the
  device name and "Bluetooth"), title, artist, elapsed and total time, a progress line, and an accent edge
  while playing.
- **Hover** a card for previous, play/pause and next. They go to that card's
  player, a phone included.
- **Drag** anywhere outside the buttons. The position (margins from the
  top-right corner) is saved in `~/.local/state/aoslive/pos` on release.
- **YouTube Music (aosmusic):** its mpv publishes MPRIS as
  `org.mpris.MediaPlayer2.mpv.YouTube_Music.instance-*` with Identity
  "YouTube Music" and art in `$XDG_RUNTIME_DIR/aosmusic/`. Play/pause goes
  through MPRIS; next and previous go to aosmusic's socket (`next`, `prev`),
  since its mpv holds one song at a time. aoslive only touches the socket
  while that player exists, so it never starts the daemon.
- **Media keys** run `aoslive play-pause|next|previous`, which drives the
  player that most recently started playing. This replaces the old
  `playerctl` binds (playerctl was never installed, so those keys did
  nothing).
- `aoslive --status` lists the players it sees; `--preview FILE.ppm`
  renders sample cards (the open center) without Wayland.

## How it works

One single-threaded process, started by Hyprland, blocked in `poll(2)`. It
reuses [aosblue](../aosblue)'s hand-written D-Bus client (no zbus, no
libdbus, no async runtime) on both buses, and draws into a shared-memory
buffer with the same tiny SDF renderer as the other Agent OS panels.

| State | What it holds | Measured |
|---|---|---|
| Nothing playing | two D-Bus sockets; no Wayland connection, no font, no timer, wakes only on player signals | 3.3 MB RSS |
| Playing | + Hyprland event socket, a `Top` layer-shell surface (`aoslive`), one redraw per second of track time | 16.5 MB RSS (17 MB with art), ~1 wakeup/s |
| Fullscreen window | the surface is destroyed (Wayland disconnected); waits for Hyprland's next focus or fullscreen event | 3.5 MB RSS |

Why a process at all when idle: nothing can D-Bus-activate a program when a
player appears, so something has to listen. Listening costs two idle
sockets and zero wakeups, which is cheaper than restarting a watcher. The
same idle process owns `org.freedesktop.Notifications` and
`org.agentos.Live`, so notifications and agent sessions add no process,
no socket and no wakeup of their own: a notification costs one D-Bus message
and, while its card shows, the surface above.

`org.agentos.Live` (path `/org/agentos/Live`), for the bar, the keyboard,
the hook and the companion app: `Center()`, `List() -> s` (JSON of the
notifications and sessions), `Dismiss(u id)` (0: all), `Invoke(u id, s action)`,
`Agent(s session, s cwd, s event, s detail)`, `Ask(s session, s cwd, s tool,
s detail) -> u`, `Answer(u id, b allow)`; signals `Changed()` and
`Answered(u id, b allow)` and `Settled(u id)` (a request answered
elsewhere: its waiting hook exits). A second aoslive finds the name taken and exits.
The bar reads `$XDG_RUNTIME_DIR/aoslive` ("unread working asking"),
rewritten only when one of those numbers changes.

Fullscreen is fullscreen proper (`hyprctl activewindow` mode bit 2), not
maximized. The surface is never created while a fullscreen window has focus,
because `allow_new_top_layers_over_existing_fullscreen` would draw a new top
layer over a game.

Album art: a `file://` URL is read directly, `http(s)://` is fetched with
`curl` (8 s timeout, 8 MB cap). Each image loads and decodes on its own
short-lived thread, which wakes the loop through a socket pair, so a slow
server never stalls the cards. It is centre-cropped to a square and kept
at no more than 128 px (64 KB), only while a card shows it. Decoders:
`zune-jpeg` and `zune-png` (pure Rust, no C libraries).

Positions are interpolated from the last reported position and the play
state, never polled. MPRIS `Seeked`, play/pause and track changes resync it.
The keyboard is never taken (`KeyboardInteractivity::None`).

Dependencies: `aosblue` (path), `smithay-client-toolkit`, `ab_glyph`,
`rustix`, `serde_json` (already in the workspace: the hook's event and the
companion app's list are JSON), and `zune-jpeg`, `zune-png` for album
art and notification icons. Runtime: `curl` (in Arch base, pacman needs it) for art over https. Release binary ~1.2 MB.

## Test

```bash
cargo test -p aoslive
python3 crates/aoslive/test/fake-player.py 30 &   # a fake MPRIS player (python-dbus)
cargo run -p aoslive                              # a card appears; hover and click
```

Checked live on Hyprland 0.57: a tablet streaming over Bluetooth (device
name, track, artist, time), the fake player and a browser tab together,
`play-pause`/`next` from the command line, album art over https, and fullscreen both ways (the
card leaves when a window goes fullscreen, a player that starts during
fullscreen shows nothing, and the card returns after). Not yet exercised
with a real pointer: hover, clicking the buttons, and dragging (including
whether Hyprland's layer animation makes the drag lag).
