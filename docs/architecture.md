# Architecture

Agent OS is a layer on top of Arch Linux, not a fork of it. Arch provides the
kernel, packages and updates; this repository adds a curated package set,
configs, a desktop of small Rust tools, and the scripts that keep a machine in
sync with the repo.

## Install flow

`install.sh` is idempotent and runs four steps, each also runnable alone:

| Step | Does |
|---|---|
| `packages` | Adds the `[cachyos]` repo at the lowest priority, installs the base lists (`packages/{pacman,cachyos}.txt`) and the list of every active layer, builds pinned AUR packages from their reviewed commit ([supply chain](supply-chain.md)), mounts a vfat `/boot` on first use instead of at boot (`x-systemd.automount` in `/etc/fstab`; ~0.8 s off startup) |
| `links` | Links or copies every config in `dotfiles/manifest.txt` to its target, writes the Hyprland layer list, sets the default theme, and removes what a layer that is now off put in place (unless the user changed it) |
| `tools` | Builds every crate in `tools/crates/` (release, LTO) into `~/.local/bin`, uninstalls crates the repo no longer ships, installs or updates Claude Code (module `claude`) |
| `units` | Applies `dotfiles/units.txt`: the enabled, disabled, masked or D-Bus-only state of every unit that differs from its package default |

It never touches the bootloader. On a blank disk, the installer image
(`iso/`, [installer.md](installer.md)) does the part before it: partitions,
base system, user and Limine, then runs it. Boot changes belong to two scripts run after
it: `scripts/snapshots` (snapshots in the boot menu; see
[snapshots.md](snapshots.md)) and `scripts/secureboot` (Secure Boot, the
anti-cheat kernel; see [gaming.md](gaming.md)).

## Layers

Every file belongs to exactly one layer, so one repo serves every machine:

| Layer | Chosen by | Lives in |
|---|---|---|
| Base | always | `dotfiles/`, `packages/{pacman,cachyos}.txt`, `tools/` |
| Hardware | detected by `scripts/hardware` (GPU vendor and generation, CPU vendor, a system battery; see [hardware.md](hardware.md)) | `packages/{gpu,cpu}-*.txt`, `dotfiles/hypr/<layer>.lua` |
| Module | opt-in, `MODULES=(...)` in a host file | `packages/<module>.txt`, manifest lines tagged `<module>`, `dotfiles/hypr/<module>.lua`, crates with a `layer` file |
| Host | `AOS_HOST=<name> ./install.sh`, remembered | `hosts/<name>/host.conf`, `hosts/<name>/hypr.lua` |

Hyprland loads `dotfiles/hypr/hyprland.lua`, then each active layer's Lua file,
then the host's, so later layers override earlier ones.

Per-user state lives in `~/.config/agent-os/`: the chosen host, a `repo` link
to the checkout (so binds and scripts work wherever it is cloned), the active
theme and the Hyprland layer list.

## Runtime model

Nothing runs that isn't needed. What is needed starts on demand and exits when
idle:

- **Socket-activated:** `deck` (per companion connection), `tune`,
  `post`, `toss` and `beam` (per command). They exit when quiet.
- **D-Bus-activated:** `bluetooth.service` starts when something asks BlueZ;
  with the `a11y` module, the accessibility bus when the first app asks for it
  (a `units.txt` line can hold for one layer: `at-spi-dbus-bus.service` is
  masked unless that module is on).
- **Session clients:** the bar, wallpaper and live cards are Wayland
  layer-shell clients started by Hyprland. They block in `poll(2)` and redraw
  only when something visible changes.
- **Timers:** oneshots, at most twice a day: the day/night theme switch, and
  with their modules the daily update check and backup.
- **Boot oneshots:** the firewall (`nftables.service`) loads its rules into the
  kernel and exits.
- **Idle:** `hypridle` (about 4 MB) sleeps until the session goes idle, then
  starts the lock screen (`scripts/lock`, which restarts `hyprlock` if it
  dies so the session never sits behind a dead lock) and turns the screens off.

`scripts/lean` enforces this. In CI (`scripts/lean repo`) it rejects an enabled
service that isn't a oneshot unless its `units.txt` line says why it stays
running (`# resident: <why>`), and a timer that fires more than twice a day or
wakes the machine from sleep unless it says why (`# wakes: <why>`). On a machine
(`scripts/check`, and inside the clean-install test) it flags units enabled
outside `units.txt`, running services nothing asked for (no socket, path, timer
or D-Bus name started them) and timers that break the same rule.
`scripts/lean wakeups` lists processes that wake more than once a second;
the clean-install test runs it on the idle system.

## Tools

All custom software is one Cargo workspace in `tools/`. The desktop tools draw
with software rendering into shared-memory Wayland buffers (no GTK, no GPU
context), talk to system services over hand-written protocol clients (D-Bus,
PulseAudio, Hyprland IPC) rather than large frameworks, and share one design
library, `ink`: the renderer, the theme loader, the font and the Instrument
controls.

```
ink ── renderer, theme, font, Instrument controls (ticks, meters, traces)
  ├─ rail     top bar           ── Hyprland IPC, pair (Bluetooth state)
  ├─ pair    Bluetooth panel   ── BlueZ over D-Bus
  ├─ fader     mixer             ── LADSPA engine inside PipeWire + Pulse protocol
  ├─ seek     command palette   ── .desktop files, Hyprland IPC, xkbcommon
  ├─ dial     settings          ── nmcli, fader, host files
  ├─ gauge     task manager      ── /proc, sysfs, NVML via dlopen
  ├─ glance    live cards: now playing, notifications, agent sessions ── D-Bus, agent hooks
  ├─ scope   voice control     ── ONNX Runtime (Parakeet, Kokoro), Claude Code, MCP (module claude)
  └─ backdrop    wallpaper: Depth or keybinds ── hyprctl binds
roster        agent registry    ── dotfiles/agents.txt; `roster open|ask` for Super+A, bar, palette, shots
snip         clipboard, shots  ── wl-paste --watch, grim, slurp, tesseract
tune        music daemon      ── YouTube Music API (curl), yt-dlp + mpv (module tune)
toss         AirDrop           ── Owly's AWDL radio and CLI, D-Bus notifications (module toss)
post         mail              ── IMAP/SMTP over rustls, your agent headless (module post)
slate        desktop icons     ── layer under the windows, inotify on ~/Desktop, Wayland drag and drop (module slate)
trellis      files as a graph  ── force layout, rclone per listing (SMB, SFTP, WebDAV, FTP), mDNS (module trellis)
beam         record, stream    ── screen-cast portal, GStreamer: NVENC / VA-API, MP4, RTMP, SRT (module beam)
deck          companion app     ── one web app; a tab per desktop module
```

## The companion app

`deck` serves a touch web app on the LAN. Each device pairs once with a code
shown on the desktop and keeps its own key; Dial lists and forgets devices.
Each desktop module has a tab that drives the same state as the desktop window
(fader's shared memory, pair's BlueZ client, and so on), so every feature
ships on both at once.

## Design language

Instrument: flat ink on a hairline grid, square corner ticks instead of borders,
monospace capitals for labels, segmented meters, OFF/ON toggles, every agent drawn
as a live scope trace, motion that snaps and settles, and an ultramarine accent.
Nothing is blurred: no compositor blur pass, no refraction on the CPU.
Themes are Omarchy-format `colors.toml` files in `themes/`; the Rust tools read
them directly and templates render the rest (terminal, launcher,
GTK, Qt, the login screen). See [themes/README.md](https://github.com/abzu-studio/agent-os/blob/main/themes/README.md).
The kit applies the [accessibility](accessibility.md) settings on top of the theme
(contrast, colour-blind safe colours, text size, reduced motion), so every tool
and the companion app follow them with no code of their own.
