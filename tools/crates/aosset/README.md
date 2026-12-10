# aosset

Agent OS Settings: display, sound, network, theme, session, backups and modules in one glass
window, instead of editing config files.

![aosset preview](preview.png)

- **Open it** with Super+I or from the app launcher. Esc closes it; nothing
  of it runs while it is closed. `aosset network` opens a section directly.
- **Display:** each monitor's resolution, refresh rate and scale. A choice is
  saved as an `hl.monitor` block in the host's `hosts/<name>/hypr.lua` and
  Hyprland reloads, so a rebuild keeps it.
- **Sound:** the output and microphone. These are the mixer's own device
  picks ([aosmix](../aosmix) A1 and Mic), so the two always agree.
- **Network:** Wi-Fi on or off, nearby networks, the wired link, through
  NetworkManager (`nmcli`). A new secured network asks for its password in
  a terminal.
- **Theme:** light or dark, the day/night schedule (`AUTO` in
  `~/.config/agent-os/daynight.conf`), and every theme in `themes/`, through
  `scripts/theme` and `scripts/daynight`.
- **Session:** reopen apps at login, on or off. Hyprland's own config does
  the work in Lua, with no extra process: it saves the open apps (command
  line, workspace, and position and size if floating) to
  `~/.config/agent-os/session` when a window opens or moves to another
  workspace and at shutdown, and launches them into place at the next start.
  Games and modules are left out. Tiled apps return to their workspace; the
  split inside it is Hyprland's usual one.
- **Backups** (module `backup`): when the last backup ran, or why it failed,
  "Back up now", and the destination. `scripts/backup` does the work; the
  destination and password are asked in a terminal (`scripts/backup init`),
  never in Settings, and kept in `~/.config/agent-os/backup.env`.
- **Modules:** the optional modules in `dotfiles/modules.txt`, switched on
  in the host's `host.conf`. They apply when the installer runs; Settings
  says when that is still to do and can start it in a terminal.

With no host picked yet, the first saved choice makes one named after the
machine (`hosts/<hostname>/`) and remembers it, as `AOS_HOST` would.

The companion app's **settings** tab shows the same sections from the same
library (`aosset::State`).

## Cost

Single-threaded, CPU-rendered like the other modules. It blocks in poll(2)
on the Wayland socket, the sound server, `nmcli monitor` and the Agent OS
state folder, and reads a section again only when one of them reports a
change. `--preview SECTION FILE.ppm` renders a section without Wayland.
