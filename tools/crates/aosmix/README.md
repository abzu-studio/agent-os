# aosmix

The Agent OS mixer: a full virtual mixing desk on PipeWire, in the spirit of
VoiceMeeter Potato, with its own look and a fraction of the weight.

![aosmix preview](preview.png)

- **Hardware inputs:** Mic (your default mic, with RNNoise noise suppression
  on the **NR** button), In 2 and In 3 (click the device line to pick any
  input).
- **Virtual inputs:** Game, Chat and Music. Apps play into them: drag an app
  from the **Now playing** tray onto one (or back onto the tray to send it
  straight to the device). WirePlumber remembers where each app goes.
- **Every strip:** fader (-60 to +12 dB), stereo peak meter, gate, one-knob
  compressor, 3-band EQ (120 Hz shelf, 1.2 kHz bell, 8 kHz shelf, ±12 dB),
  pan, MONO, SOLO, MUTE, and the bus matrix: send it to any of A1-A3 and
  B1-B3.
- **Hardware outputs A1-A3:** A1 follows your default output; pick a device
  for A2 and A3 (speakers, a second headset, HDMI).
- **Virtual outputs B1-B3:** microphones apps can record: **Agent OS Mic**,
  **Agent OS B2** and **Agent OS B3** (pick them in Discord or OBS).
- **Every bus:** fader, meter, compressor, EQ, pan, MONO, MUTE and **REC**,
  which records the bus to `~/Music/aosmix/<bus>-<time>.flac` and keeps going
  with the window closed (click again to stop).
- **Presets 1-4** in the header: click to load, right-click to save the mix.
- It is a module: Super+Shift+M shows or hides its own workspace
  (`special:mixer`), starting it the first time. Move it to a regular
  workspace (Super+Shift+1-0) and it tiles beside other windows.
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

The window, the engine and [aospad](../aospad) (the iPad companion) share one
580-byte memory page (`$XDG_RUNTIME_DIR/aosmix`, `src/mix.rs`): the window and
aospad write parameters, the engine writes meter peaks into a copy for each
reader, all as relaxed atomics. A knob takes effect on the
next quantum; no sockets, no messages, no locks, and the audio thread never
makes a syscall. The mix is saved to `~/.local/state/aosmix/live` (presets
`1`-`4` next to it) and the engine loads it when it starts.

Strips and buses are loopbacks that meet the engine by channel position
(`AUXn`, `stream.dont-remix`), so the engine is no device and apps never list
it. The graph is `dotfiles/config/pipewire/aosmix.conf`, run by
`aosmix.service` as its own PipeWire client: updating the mixer restarts that
service, never PipeWire. Every node is passive, so with nothing playing or
recording the whole graph sleeps (checked: the headset suspends).

The window is an empty tile (xdg-shell) with the panel as a centred
subsurface, drawn into a shared-memory buffer (same
stack as aosbar, no GPU, no toolkit). It talks to pipewire-pulse in pure Rust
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
manifest, `tools` installs the plugin to `~/.local/lib/ladspa/aosmix.so` and
enables `aosmix.service`, and `hypr/hyprland.lua` binds SUPER + SHIFT + M,
runs `aosmix --restore` at login and blurs the panel. On a running system,
after `install.sh`: `systemctl --user start aosmix`.

To remove: `systemctl --user disable --now aosmix`, then delete the service
link and `~/.local/lib/ladspa/aosmix.so`.
