# keywall

The Agent OS wallpaper, in two looks:

- **Depth** (the default): the theme's accent as two glows, bright from the
  top right and pooling deep at the bottom left, under the faint hairline grid
  of the Instrument design. Drawn
  from `colors.toml` at the output's exact size, so it fits any resolution and
  aspect, and every theme and light/dark mode gets its own.
- **Keybinds:** every Hyprland keybind, read live from `hyprctl binds`.

![Depth in the dark and light themes](../../../docs/media/wallpaper.jpg)

![The keybinds wallpaper](preview.png)

Switch with **Super+Shift+W** (`keywall toggle`), Settings (Theme) or the
companion app's Settings tab. The choice is one word, `depth` or `keys`, in
`~/.config/agent-os/wallpaper`; the running keywall watches that file
(inotify) and redraws when it changes.

- Wayland layer-shell surface on the background layer, software rendered
  into one shared-memory buffer. No GPU context, no image file, no
  wallpaper daemon package.
- Event driven: sleeps in poll(2) on the Wayland socket, Hyprland's event
  socket and an inotify watch on the choice file. On `configreloaded` it
  re-reads the binds and theme, and redraws only if they changed. Zero
  wakeups otherwise.
- Cost at 3440x1440: ~19 MB shared memory for the frame (the same as any
  wallpaper tool holding a full-size image), ~3 MB private, ~60 ms to draw (either look).
- Binds are grouped (Apps, Windows, Workspaces, Media keys) and condensed:
  digit runs become `1 … 0`, arrow sets become `← → ↑ ↓`, keys sharing a
  description share a row. Give every bind a `description` in
  `hyprland.lua` and it shows up here with no other change.
- Colours come from the active theme (`themes/`, Omarchy's colors.toml
  format) and redraw on `scripts/theme`. Layout
  scales with output height and wraps to two lines on narrow screens.
- Draws with the shared renderer in `aoskit::draw`, like every panel.

```sh
cargo build --release -p keywall
keywall --preview out.ppm [2560x1440]   # render the chosen look without Wayland
keywall toggle                           # switch between Depth and the keybinds
```

Started from `hyprland.lua` (`hyprland.start`), and Hyprland's own default
wallpaper and logo are turned off there since this covers them.
