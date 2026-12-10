# keywall

Wallpaper that lists every Hyprland keybind, read live from `hyprctl binds`.

![preview](preview.png)

- Wayland layer-shell surface on the background layer, software rendered
  into one shared-memory buffer. No GPU context, no image file, no
  wallpaper daemon package.
- Event driven: sleeps in poll(2) on the Wayland socket and Hyprland's event
  socket. On `configreloaded` it re-reads the binds and redraws only if they
  changed. Zero wakeups otherwise.
- Cost at 3440x1440: ~19 MB shared memory for the frame (the same as any
  wallpaper tool holding a full-size image), ~3 MB private, ~60 ms to draw.
- Binds are grouped (Apps, Windows, Workspaces, Media keys) and condensed:
  digit runs become `1 … 0`, arrow sets become `← → ↑ ↓`, keys sharing a
  description share a row. Give every bind a `description` in
  `hyprland.lua` and it shows up here with no other change.
- Colours come from the active theme (`themes/`, Omarchy's colors.toml
  format) and redraw on `scripts/theme`. Layout
  scales with output height and wraps to two lines on narrow screens.
- Draws with the shared renderer in `aosglass::draw`, like every panel.

```sh
cargo build --release -p keywall
keywall --preview out.ppm [2560x1440]   # render without Wayland
```

Started from `hyprland.lua` (`hyprland.start`), and Hyprland's own default
wallpaper and logo are turned off there since this covers them.
