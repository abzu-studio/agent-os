# aospal

The Agent OS command palette: one box for apps, open windows, settings,
keybinds, files, and questions for your AI agent. **Super+K** opens it; **Super+R**
opens it on the Apps filter. Press the key again, or Esc, to close it.

![aospal preview](preview.png)

- **Type** to search everything at once. Matching is fuzzy: letters in order,
  with runs, word starts (`tm` finds Task Manager) and the start of a name
  counting most; the matched letters light up. It learns: what you run often
  and lately rises, and what you picked for a query leads the next time you
  type it (or the start of it). The top right shows how many matched and how
  long finding them took.
- **The selection shows large** beside the list: a file's first lines (or a
  folder's contents, or the picture itself), a window's workspace as a map with
  the window lit, its memory and size, a theme's colours, a keybind's keys, a
  clip's text or image, a module's state, a snapshot's date.
- **Enter** runs the selected row; **Alt+Enter** its other action (close a
  window, open a file's folder, forget a clip). **Ctrl+Enter** makes the row the
  subject of a question for your agent: it sits as a chip before the cursor,
  you type the question, Enter hands both over (a file's question runs in its
  folder). Esc or Backspace drops the subject.
- **Sums and conversions** answer as you type and Enter copies the result:
  `2^10`, `15% of 80`, `sqrt(2)`, `3.5 km in mi`, `72 f to c`, `1 gib in mb`,
  `90 min in h`, `255 to hex`, `0xff + 1`; a conversion lists the same quantity
  in the other units too.
- **Up/Down** (or Ctrl+P/N, the mouse wheel) move, **Tab** switches the filter
  (All, Apps, Windows, Settings, Keys, Files, Clips). Ctrl+W deletes a word,
  Ctrl+U the whole query.
- **Apps** are the desktop entries in the XDG data directories.
- **Windows** focus the window, wherever it is.
- **Settings**: light or dark, every theme, the modules workspace, the focused
  window's fullscreen, floating and close, power, every optional module
  (ON/OFF; Enter opens Settings > Modules), and system snapshots (take one now;
  Enter on one lists what changed since).
- **Keys** lists every Hyprland bind that has a description. Running one
  presses it: after the palette closes, a short-lived virtual keyboard sends
  the combo, so it does exactly what the shortcut does.
- **Files**: recently used files (apps that keep `recently-used.xbel`, and what
  you opened from the palette), or type a path (`~/`, `/`) to browse a
  folder. Enter opens it with its default app.
- **Clips**: the clipboard history ([aosclip](../aosclip)); Enter copies one again.
- **Ask** your agent is always the last row ("Ask Claude", "Ask Codex"...):
  Enter opens it in a terminal with your query (`aosagent ask`; see
  [aosagent](../aosagent)), its scope trace running as the palette folds away.
  No agent installed, no row.
- The companion app's Palette tab lists the same items, previews the one you
  tap beside the list (tap again to run it), works out sums, and asks your
  agent about any of them (`aospal --list`, `--detail ID`, `--run ID`).
- `aospal --pick TITLE` is a chooser for other tools: it lists the
  `id<TAB>title<TAB>sub<TAB>hint` lines on stdin as they arrive and prints the
  picked id (AirDrop's device picker, `aosdrop send`).

## How it works

Nothing runs until you open it. The prompt draws at once and the rest unfolds
under it while it reads the desktop entries, Hyprland's windows and binds, the
recent-files list and the clipboard history, once. Then it blocks in poll(2)
on the Wayland socket and redraws only when something changes. A preview
reads a little (a file's first 8 KB, a folder, the window's workspace over
Hyprland's socket) when the selection moves; a picture is decoded only once
the selection has come to rest on it, so holding an arrow key never stalls. A
layer surface on the overlay layer takes the keyboard while it is open;
keys go through xkbcommon, so every layout types correctly.

Drawn on the CPU into a shared-memory buffer, as the other panels are; the
selection (an accent wash with a marker), the filter marker and the unfolding
glide on the Instrument kit's MOVE spring and the preview fades in on its FADE
spring (`aoskit`). The agent row's trace beats only while it is selected. Everything it starts goes through Hyprland
(`exec_cmd`), so apps get the session's environment and outlive the palette.

What ran, how often, when, and from which queries is kept in
`~/.local/state/agent-os/palette`.

```sh
aospal --preview out.ppm   # render with sample results, no Wayland needed
AOSPAL_QUERY="3.5 km in mi" aospal --preview out.ppm   # another scene
```
