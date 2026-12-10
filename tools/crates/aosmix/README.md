# aosmix

The Agent OS mixer: a full virtual mixing desk on PipeWire, in the spirit of
VoiceMeeter Potato, with its own look and a fraction of the weight.

![aosmix preview](preview.png)

- **Hardware inputs:** Mic (your default mic, with RNNoise noise suppression
  on the **NR** button), In 2 and In 3.
- **Virtual inputs:** Game, Chat and Music. Game is the default output, so
  every app plays through the mixer; drag an app from the **Now playing**
  tray onto Chat or Music (or back onto the tray to play it straight on A1's
  device). WirePlumber remembers where each app goes. While the engine is
  stopped, apps fall back to the hardware default.
- **Every strip:** fader (-60 to +12 dB), stereo peak meter, gate, one-knob
  compressor, 3-band EQ (120 Hz shelf, 1.2 kHz bell, 8 kHz shelf, ±12 dB),
  pan, MONO, SOLO, MUTE, and the bus matrix: send it to any of A1-A3 and
  B1-B3.
- **Hardware outputs A1-A3:** pick a device for each (headphones, speakers,
  HDMI). A1 starts on the hardware default and plays the mix you hear; with
  no device on A1, the hardware stays the default output.
- **Devices:** click a hardware strip's or bus's device line for its list:
  Default (Mic), None, then every device. The pick is kept by device
  name, so it comes back by itself after a restart, a reboot, a Bluetooth
  reconnect or a replug; while the device is away the strip shows it as
  *away* and is silent, never sent to another device. Esc or a click
  elsewhere closes the list.
- **Virtual outputs B1-B3:** microphones apps can record: **Agent OS Mic**,
  **Agent OS B2** and **Agent OS B3** (pick them in Discord or OBS).
- **Every bus:** fader, meter, compressor, EQ, pan, MONO, MUTE and **REC**,
  which records the bus to `~/Music/aosmix/<bus>-<time>.flac` and keeps going
  with the window closed (click again to stop).
- **Presets 1-4** in the header: click to load, right-click to save the mix.
- **5 ms** in the header: low latency for every app. PipeWire runs its graph
  at 256 frames (5.3 ms at 48 kHz) instead of choosing up to 1024 (21 ms),
  for games, calls and monitoring. A little more CPU while sound plays,
  nothing when quiet. Kept across restarts; the companion app has the same
  switch, and `aosmix --latency low|normal` sets it from a script or keybind.
- **Realtime priority:** the sound server's threads run realtime
  (SCHED_FIFO), so audio never crackles under a full CPU. The base installs
  `realtime-privileges` and adds you to its `realtime` group (next login); no
  daemon runs for it.
- It is a module: it tiles with the other modules on their shared workspace
  (`name:modules`, Super+`), and fills its tile: strips widen and faders lengthen
  with it, text grows up to 1.5x.
- Drag or scroll any fader or knob row; right-click resets it. Esc closes.
- Colours follow the active theme (`~/.config/agent-os/theme/colors.toml`).

## How it works

```
Mic -> RNNoise --+                     +--> A1 A2 A3  hardware outputs
In 2, In 3 ------+--> aosmix engine ---+
Game Chat Music -+    (12 ch in/out)   +--> B1 B2 B3  virtual mics
```

The whole mix is one PipeWire filter-chain node running aosmix's own engine,
a LADSPA plugin built from this crate (`src/dsp.rs`, `src/ladspa.rs`): EQ,
gate, compressor, pan, mono, solo, faders, the bus matrix and the meters for
all 12 channels, in 32-sample chunks with every gain change ramped, so
nothing clicks. It does about 10 µs of work per quantum and adds no latency:
no buffering, no lookahead, nothing between the strips and the buses but
arithmetic.

The window, the engine and [aospad](../aospad) (the companion app) share one
580-byte memory page (`$XDG_RUNTIME_DIR/aosmix`, `src/mix.rs`): the window and
aospad write parameters, the engine writes meter peaks into a copy for each
reader, all as relaxed atomics. A knob takes effect on the
next quantum; no sockets, no messages, no locks, and the audio thread never
makes a syscall. The mix is saved to `~/.local/state/aosmix/live` (presets
`1`-`4` next to it) and the engine loads it when it starts.

Each device stream (Mic, In 2, In 3, A1-A3) takes its device from its
`target.object` in PipeWire's default metadata, by node name: the window
sets it and `aosmix --restore` sets it again whenever the engine starts
(`ExecStartPost` in `aosmix.service`), from `~/.local/state/aosmix/devices`.
WirePlumber does all the linking: `node.linger` and `node.dont-fallback` keep
a stream waiting for an absent device instead of destroying it or falling back
to the default, and None is a link to a silent half-loopback (`aos.none`,
`aos.none.src`), so WirePlumber also breaks every link it made.

Strips and buses are loopbacks that meet the engine by channel position
(`AUXn`, `stream.dont-remix`), so the engine is no device and apps never list
it. The graph is `dotfiles/config/pipewire/aosmix.conf`, run by
`aosmix.service` as its own PipeWire client: updating the mixer restarts that
service, never PipeWire. Every node is passive, so with nothing playing or
recording the whole graph sleeps (checked: the headset suspends).

The window is an xdg-shell toplevel laid out for its tile, drawn into a
shared-memory buffer (same stack as aosbar, no GPU, no toolkit). It talks to pipewire-pulse in pure Rust
only for devices and apps. Meters repaint only their own rectangles, at most
30 times a second.

| | aosmix |
|---|---|
| Engine | ~10 µs per quantum for all 12 channels; one ~6 MB process, asleep when idle |
| Window, closed | nothing running (`--restore` runs once at login and exits) |
| Window, open | ~11 MB RSS; idle in `poll(2)` |

Dependencies: `smithay-client-toolkit`, `ab_glyph`, `rustix` (shared with
aosbar), `pulseaudio` (native protocol client, pure Rust). The LADSPA ABI is
written by hand; its FFI and the one mmap are the crate's only unsafe code.

## Install

`install.sh` covers it: `noise-suppression-for-voice` is in
`packages/pacman.txt`, `~/.config/pipewire` and the service are in the
manifest, `tools` installs the plugin to `~/.local/lib/ladspa/aosmix.so`, restarts
`aosmix.service` when the plugin or the graph changed (not during a game) and
enables it, and `hypr/hyprland.lua` starts it on
the modules workspace and runs `aosmix --restore` at login. On a running system,
after `install.sh`: `systemctl --user start aosmix`.

To remove: `systemctl --user disable --now aosmix`, then delete the service
link and `~/.local/lib/ladspa/aosmix.so`.
