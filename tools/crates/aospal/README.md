# aospal

The Agent OS command palette: one box for apps, open windows, settings,
keybinds, files, and questions for your AI agent. **Super+K** opens it; **Super+R**
opens it on the Apps filter. Press the key again, or Esc, to close it.

![aospal preview](preview.png)

- **Type** to search everything at once. Matches rank by prefix, then word
  start, then anywhere, then letters in order; what you run often rises.
- **Enter** runs the selected row, **Up/Down** (or Ctrl+P/N, the mouse wheel)
  move, **Tab** switches the filter (All, Apps, Windows, Settings, Keys, Files).
  Ctrl+W deletes a word, Ctrl+U the whole query.
- **Apps** are the desktop entries in the XDG data directories.
- **Windows** focus the window, wherever it is.
- **Settings**: light or dark, every theme, the modules workspace, the focused
  window's fullscreen, floating and close, and power (suspend, restart, shut
  down, log out).
- **Keys** lists every Hyprland bind that has a description. Running one
  presses it: after the palette closes, a short-lived virtual keyboard sends
  the combo, so it does exactly what the shortcut does.
- **Files**: recently used files, or type a path (`~/`, `/`) to browse a
  folder. Enter opens it with its default app.
- **Ask** your agent is always the last row ("Ask Claude", "Ask Codex"...):
  Enter opens it in a terminal with your query (`aosagent ask`; see
  [aosagent](../aosagent)). No agent installed, no row.
- The companion app's Palette tab lists the same items and runs them on the
  desktop (`aospal --list`, `aospal --run ID`).
- `aospal --pick TITLE` is a chooser for other tools: it lists the
  `id<TAB>title<TAB>sub<TAB>hint` lines on stdin as they arrive and prints the
  picked id (AirDrop's device picker, `aosdrop send`).

## How it works

Nothing runs until you open it. It reads the desktop entries, Hyprland's
windows and binds, and the recent-files list once when it opens, then blocks
in poll(2) on the Wayland socket and redraws only when something changes. A
layer surface on the overlay layer takes the keyboard while it is open;
keys go through xkbcommon, so every layout types correctly.

Drawn on the CPU into a shared-memory buffer, as the other panels are; the
selection (an accent wash with a marker) and the filter marker glide on the
Instrument kit's MOVE spring (`aoskit`). Everything it starts goes through Hyprland
(`exec_cmd`), so apps get the session's environment and outlive the palette.

How often each item runs is kept in `~/.local/state/agent-os/palette`.

```sh
aospal --preview out.ppm   # render with sample results, no Wayland needed
```
