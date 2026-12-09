# aoslive

Agent OS live activities: square, floating cards that show what is playing,
with controls on hover. Drag them anywhere; the spot is remembered. They
hide while the focused window is fullscreen and come back when it isn't.

![aoslive preview](preview.png)

- **What shows:** every MPRIS player on the session bus (the SoundCloud
  client, browsers, mpv) and a phone or iPad streaming to this PC over
  Bluetooth (BlueZ's AVRCP player: title, artist, length, position). Up to
  three cards, playing first, newest on top. A paused player stays for
  5 minutes so it can be resumed, then its card goes.
- **Each card:** source (app name, or the device name and "Bluetooth"),
  title, artist, elapsed and total time, a progress line, and an accent edge
  while playing.
- **Hover** a card for previous, play/pause and next. They go to that card's
  player, a phone included.
- **Drag** anywhere outside the buttons. The position (margins from the
  top-right corner) is saved in `~/.local/state/aoslive/pos` on release.
- **Media keys** run `aoslive play-pause|next|previous`, which drives the
  top card's player. This replaces the old `playerctl` binds (playerctl was
  never installed, so those keys did nothing).
- `aoslive --status` lists the players it sees; `--preview FILE.ppm`
  renders sample cards without Wayland.

## How it works

One single-threaded process, started by Hyprland, blocked in `poll(2)`. It
reuses [aosblue](../aosblue)'s hand-written D-Bus client (no zbus, no
libdbus, no async runtime) on both buses, and draws into a shared-memory
buffer with the same tiny SDF renderer as the other Agent OS panels.

| State | What it holds |
|---|---|
| Nothing playing | two D-Bus sockets; no Wayland connection, no font, no timer, wakes only on player signals |
| Playing | + Hyprland event socket, a `Top` layer-shell surface (`aoslive`), one redraw per second of track time |
| Fullscreen window | the surface is destroyed (Wayland disconnected); waits for Hyprland's next focus or fullscreen event |

Why a process at all when idle: nothing can D-Bus-activate a program when a
player appears, so something has to listen. Listening costs two idle
sockets and zero wakeups, which is cheaper than restarting a watcher.

Fullscreen is fullscreen proper (`hyprctl activewindow` mode bit 2), not
maximized. The surface is never created while a fullscreen window has focus,
because `allow_new_top_layers_over_existing_fullscreen` would draw a new top
layer over a game.

Positions are interpolated from the last reported position and the play
state, never polled. MPRIS `Seeked`, play/pause and track changes resync it.
The keyboard is never taken (`KeyboardInteractivity::None`).

Dependencies: `aosblue` (path), `smithay-client-toolkit`, `ab_glyph`,
`rustix`, all already in the workspace. Release binary ~0.9 MB.

## Test

```bash
cargo test -p aoslive
python3 crates/aoslive/test/fake-player.py 30 &   # a fake MPRIS player (python-dbus)
cargo run -p aoslive                              # a card appears; hover and click
```

The Bluetooth path was checked live with an iPad streaming to the PC: the
card shows the device name, track, artist and time.
