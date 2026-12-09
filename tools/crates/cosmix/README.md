# cosmix

The Claude OS mixer: virtual audio strips and buses on PipeWire, in the
spirit of VoiceMeeter, with its own look.

![cosmix preview](preview.png)

- **Inputs:** Mic (your mic through RNNoise noise suppression, which also
  mutes it between words),
  Game, Chat and Music. Each has a fader, a live peak meter, mute, and route
  buttons: **A** sends it to your phones, **B** to the stream mic.
- **Outputs:** Bus A "Phones" (any output device) and Bus B "Stream", which
  apps see as a microphone called **Claude OS Mic** (pick it in Discord or OBS).
- **Now playing:** every app making sound. Drag one onto Game, Chat or Music
  to route it there, or back onto the tray to send it straight to the device.
  WirePlumber remembers where each app goes.
- Click the device under Mic or Phones to switch to the next device. Scroll
  a strip to nudge its fader, right-click it for 0 dB. Esc closes.
- Colours follow the active theme (`~/.config/claude-os/theme/colors.toml`).

## How it works

The routing is plain PipeWire, declared in
`dotfiles/config/pipewire/pipewire.conf.d/cosmix.conf`: four null-sink
strips, two loopback buses, one loopback per route and an RNNoise filter
chain for the mic (`noise-suppression-for-voice`; PipeWire's built-in gate
never opens on 1.6). It keeps working with the window closed. Every node is passive, so the
graph sleeps when nothing plays (checked: the HyperX sink suspends).

The window is a layer-shell panel drawn into a shared-memory buffer (same
stack as cosbar, no GPU, no toolkit). It talks to pipewire-pulse over the
native PulseAudio protocol in pure Rust, so nothing links against
libpipewire and the build needs no clang. Meters are 30 Hz peak streams that
exist only while the window is open, and only their rectangles repaint.

| | cosmix |
|---|---|
| Binary | ~1.1 MB, pure Rust |
| Closed | nothing running (`--restore` runs once at login and exits) |
| Open | ~11 MB RSS; idle in `poll(2)`; ~5% of one core while meters move (30 fps cap) |

Dependencies: `smithay-client-toolkit`, `ab_glyph`, `rustix` (shared with
cosbar), `pulseaudio` (native protocol client, pure Rust).

## Install

```sh
cd ~/projects/claude-os
sudo pacman -S --needed noise-suppression-for-voice   # mic chain (in packages/pacman.txt)
scripts/bootstrap.sh --tools --links   # builds cosmix, links ~/.config/pipewire
systemctl --user restart pipewire pipewire-pulse wireplumber
~/.local/bin/cosmix --restore          # safe defaults: B off except the mic
```

Then add `dotfiles/config/cosmix/hyprland.lua` to `~/.config/hypr/hyprland.lua`
(SUPER + SHIFT + M toggles the mixer, login restore, background blur).

Saved state: `~/.local/state/cosmix`. To remove: unlink
`~/.config/pipewire` and restart the three services.
