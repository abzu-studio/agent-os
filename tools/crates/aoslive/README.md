# aoslive

Agent OS live activities: square, floating cards that show what is playing,
with controls on hover. Drag them anywhere; the spot is remembered. They
hide while the focused window is fullscreen and come back when it isn't.

![aoslive preview](preview.png)

- **What shows:** every MPRIS player on the session bus (aosmusic's YouTube
  Music, browsers, mpv) and a phone or iPad streaming to this PC over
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
- **YouTube Music (aosmusic):** its Brave publishes MPRIS like any other
  Brave, so aoslive asks the bus for the player's process and checks for
  aosmusic's profile (`--user-data-dir=~/.local/share/aosmusic`). That card
  is labelled YouTube Music, and its buttons go to aosmusic's socket
  (`toggle`, `next`, `prev`), falling back to MPRIS. aoslive never connects
  to the socket on its own, so it never starts the daemon; track data comes
  from MPRIS, so there is no 500 ms watch stream to wake on.
- **Media keys** run `aoslive play-pause|next|previous`, which drives the
  player that most recently started playing. This replaces the old
  `playerctl` binds (playerctl was never installed, so those keys did
  nothing).
- `aoslive --status` lists the players it sees; `--preview FILE.ppm`
  renders sample cards without Wayland.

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
sockets and zero wakeups, which is cheaper than restarting a watcher.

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
`rustix` (already in the workspace), and `zune-jpeg`, `zune-png` for album
art. Runtime: `curl` (in Arch base, pacman needs it) for art over https. Release binary ~1.2 MB.

## Test

```bash
cargo test -p aoslive
python3 crates/aoslive/test/fake-player.py 30 &   # a fake MPRIS player (python-dbus)
cargo run -p aoslive                              # a card appears; hover and click
```

Checked live on Hyprland 0.57: an iPad streaming over Bluetooth (device
name, track, artist, time), the fake player and a browser tab together,
`play-pause`/`next` from the command line, album art over https, and fullscreen both ways (the
card leaves when a window goes fullscreen, a player that starts during
fullscreen shows nothing, and the card returns after). Not yet exercised
with a real pointer: hover, clicking the buttons, and dragging (including
whether Hyprland's layer animation makes the drag lag).
