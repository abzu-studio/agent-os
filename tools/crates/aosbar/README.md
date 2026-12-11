# aosbar

The Agent OS top bar for Hyprland.

![aosbar preview](preview.png)

- **Centre:** Claude's spark. Click or tap it to open Claude. Past a hairline,
  a thin tablet outline whose screen lights in the accent while the companion app
  ([aospad](../aospad)) has a client connected (an inotify watch on
  `$XDG_RUNTIME_DIR/aospad`, no polling).
- **Left:** workspaces. Click one to switch to it; hover one for a live
  preview of its windows (refreshed 4 times a second, only while hovering).
- **Beside the spark:** how many Claude Code sessions are at work, in the
  accent, or in yellow while one waits for a permission answer. Click it for
  their cards in the notification center ([aoslive](../aoslive)).
- **Right:** the notification center's bell (an accent dot while something
  arrived since it was last opened; click it or press Super+N), 
  Both follow aoslive's state file, `$XDG_RUNTIME_DIR/aoslive`, through the
  same inotify watch as the companion marker: no polling. Then light/dark (a sun by day, a moon by night; click to flip it until
  the next scheduled switch, as Super+Shift+T does), the Bluetooth rune (lit while a device is connected, dim
  while the radio is off; click it for [aosblue](../aosblue)), a fullscreen
  toggle for the focused window, on a laptop the battery (its charge in
  percent; the accent while charging, yellow when low), and the clock. The rune follows BlueZ's
  signals on the system bus, with aosblue's small D-Bus client: no polling.

## Why a custom bar

| | aosbar | ironbar / Waybar |
|---|---|---|
| Toolkit | none: Wayland shm buffer, own anti-aliased shapes | GTK 4 / GTK 3 |
| Idle memory | ~4.3 MB RSS (measured on a 3440 px wide output) | tens of MB |
| Idle CPU | wakes once a minute for the clock (and a laptop's charge), otherwise blocked in `poll(2)`; a charger plugged in or out wakes it through the kernel's uevent socket | timers and polling per module |
| Binary | ~0.9 MB, pure Rust, no C libraries linked | large dependency tree |

ironbar and Waybar are good general bars. This one does only what we need,
so it can skip GTK, CSS and GPU contexts entirely. It redraws only when
something visible changes: a workspace event, a hover, or the minute rolling
over.

Dependencies: `smithay-client-toolkit` (Wayland and layer-shell, default
features off), `ab_glyph` (text), `rustix` (`poll`, already pulled in by
smithay), `wayland-protocols-hyprland` (window capture for the preview), `aosblue`
(the Bluetooth state, from this workspace). Runtime: `setsid` (util-linux) and `fc-match` (fontconfig), both
already on any Arch desktop.

## Install

```sh
cd "$(readlink ~/.config/agent-os/repo)"
./install.sh tools links   # builds ~/.local/bin/aosbar, links ~/.config/aosbar
```

Then add the block in `dotfiles/config/aosbar/hyprland.lua` to
`~/.config/hypr/hyprland.lua` so the bar starts with Hyprland. To start it
right away without logging out:

```sh
setsid -f ~/.local/bin/aosbar
```

Set `claude =` in `~/.config/aosbar/config` to the same command your
Super+A bind runs.

## Remove

```sh
pkill -x aosbar
rm ~/.local/bin/aosbar ~/.config/aosbar
```

Then delete the aosbar block from `hyprland.lua`. Nothing else is touched.

## Config

`~/.config/aosbar/config`, `key = value`:

| Key | Default | Meaning |
|---|---|---|
| `claude` | `brave --app=https://claude.ai` | shell command for the Claude button |
| `height` | `34` | bar height, logical pixels |
| `font` | fontconfig `sans-serif` | path to a .ttf/.otf/.ttc |
| `font_size` | `13` | text size |
| `clock` | `true` | show the clock |
| `workspaces` | `true` | show workspaces |

`aosbar --preview out.ppm` renders the bar to an image without Wayland.

## Notes

- The workspace preview uses Hyprland's `hyprland-toplevel-export-v1`.
  While hovering it costs one window capture per window every 250 ms;
  closing it frees the capture buffers. Windows that can't be captured
  show as boxes with their app name.

- Hyprland 0.55+ with a Lua config changed the IPC `dispatch` syntax. aosbar
  sends the Lua form (`hl.dsp.window.fullscreen`, `hl.dsp.focus`) first and
  falls back to the old one, so it works with either config style.
- The bar sits on the `top` layer, so a fullscreen window covers it. Leave
  fullscreen with your keybind (or click the button before entering it
  again).
- Local time comes from `/etc/localtime` (or `$TZ`), including DST rules,
  without a date/time crate. Restart the bar after changing timezone.
