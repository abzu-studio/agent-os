<div align="center">

# Agent OS

**An Arch-based Linux distribution built around AI agents, and obsessively optimized.**

[![CI](https://github.com/abzu-studio/agent-os/actions/workflows/ci.yml/badge.svg)](https://github.com/abzu-studio/agent-os/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/abzu-studio/agent-os?color=3341c9)](https://github.com/abzu-studio/agent-os/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-3341c9)](LICENSE)

[Install](#install) · [Tour](#tour) · [Modules](#modules-and-hosts) · [Docs](#documentation) · [Releases](https://github.com/abzu-studio/agent-os/releases) · [Contributing](docs/CONTRIBUTING.md)

</div>

One command turns a clean Arch install into a fast, minimal Hyprland desktop
where your AI agent is part of the system (Claude Code by default; Codex,
Gemini CLI or your own as a module): you can talk to it, hand it a screenshot,
approve its actions from a notification, or run it from the command palette.
Everything the desktop needs is a small Rust tool drawn in one design
language, Instrument (flat ink, corner ticks, mono type, every agent a live
scope trace), nothing runs until it is needed, and every
update can be undone from the boot menu.

![Agent OS in its Instrument look: the command palette over the task manager, whose graphs split out what AI agents use, with live cards for a song, two agent sessions and notifications on the Depth wallpaper](docs/media/desktop.png)

## Highlights

- **Agent-first, any agent.** Claude Code is installed and kept current by
  default; Codex, Gemini CLI or any agent you add are modules, and every
  agent-aware part of the desktop follows the one you pick. Hold
  **Super+Space** and talk: speech is recognized on your own machine, Claude
  acts on the desktop through an MCP server, and answers aloud. Agent
  sessions show up as live cards you can approve from anywhere.
- **Lean by design.** No idle services. Everything starts on demand (socket,
  D-Bus, path or device activation) and exits when idle. The top bar idles at
  about 4 MB and wakes once a minute.
- **A desktop of small Rust tools.** Top bar, command palette, notification
  center, settings, mixer, Bluetooth, task manager and clipboard (rail, seek, glance,
  dial, fader, pair, gauge, snip), each
  software-rendered with no toolkit and built with LTO.
- **Undo anything.** A btrfs snapshot before every update and install, each
  one bootable from the boot menu, updates that roll themselves back if the
  desktop stops starting, plus encrypted daily backups with
  [restic](https://restic.net) when you want them off the machine.
- **Secure by default.** A lock screen, a firewall that lets in only the
  companion app from the local network, and signed releases that updates
  verify before installing ([supply chain](docs/supply-chain.md)).
- **A companion app.** Every desktop module as a touch surface on a tablet,
  laptop or any browser, served from your machine over the LAN.
- **One design language.** Instrument: flat ink on a hairline grid, corner
  ticks instead of borders, mono capitals, segmented meters, no blur, so every
  redraw is fills and lines. The desktop and the companion app share it.

## Tour

**Talk to it.** Soft shapes in colours of their own, over your desktop as
it falls out of focus: your voice is a ribbon, a window you name stays sharp
where it stands, the agent thinks as a knot of glass turning in space, and then the same shape becomes what it acts on (the window itself, the
sound level, the Bluetooth devices around you) while it works, and a picture of
its answer (the weather, a figure, a few bars) as it speaks.

![Voice control: listening, thinking, acting and answering](docs/media/voice.gif)

<table>
<tr>
<td width="50%">

**Command palette.** **Super+K** searches apps, windows, settings, modules,
keybinds, files and the clipboard in one fuzzy box that learns what you pick,
shows the selection large (a file's lines, a window on its workspace map),
works out sums and unit conversions, and **Ctrl+Enter** asks your agent about
whatever is selected.

</td>
<td width="50%">

**Notification center.** **Super+N** or the bar's bell. Notifications wait
quietly under fullscreen apps, and each agent session is a card with Allow
and Deny whose trace beats while it works. **Super+Shift+N** hides the
player and agent cards (they stay in the bar and the center).

</td>
</tr>
<tr>
<td><img src="docs/media/palette.png" alt="The command palette: fuzzy results with matched letters lit, and the selected window shown on a map of its workspace"></td>
<td><img src="docs/media/notifications.png" alt="The notification center with now playing, agent sessions and notifications"></td>
</tr>
<tr>
<td>

**Dial.** **Super+I**: display (brightness, resolution, refresh rate,
scale, adaptive sync, HDR, night light), sound, network, power, theme,
accessibility, session restore, backups, updates, your agent and modules, saved to your machine's host file so a
reinstall gets them back.

</td>
<td>

**A real mixer.** Virtual strips and buses on PipeWire with realtime
priority, noise suppression, EQ and per-app routing.

</td>
</tr>
<tr>
<td><img src="docs/media/settings.png" alt="Dial in the light theme, open on Display: night light, brightness, resolution, refresh rate, scale, adaptive sync and HDR"></td>
<td><img src="docs/media/mixer.png" alt="fader, the mixer"></td>
</tr>
<tr>
<td>

**Updates that undo themselves.** One command, Dial or the companion
app: a snapshot first, the signed release's changelog and the packages, and
if the desktop doesn't start afterwards, the earlier versions come back by
themselves.

</td>
<td>

**See what your agents use.** The task manager splits CPU, memory and GPU
into what AI agents use and everything else, next to one graph for the whole
machine's power draw.

</td>
</tr>
<tr>
<td><img src="docs/media/updates.png" alt="Dial open on Updates: a signed release and four packages ready, with Update now, Check now and Roll back"></td>
<td><img src="docs/media/task.png" alt="gauge, the task manager, with agent shares in the CPU, memory and GPU graphs and total power"></td>
</tr>
</table>

**Light and dark.** Every tool, the terminal, GTK and Qt apps, browsers and the
companion app follow the theme, on a schedule or with **Super+Shift+T**.

![The desktop switching between the light and dark themes](docs/media/light-dark.gif)

**Depth, the wallpaper.** The theme's accent as two low glows under a hairline grid,
drawn at your screen's exact resolution with no image file, and recoloured
with every theme. **Super+Shift+W**, Dial or the companion app switch it
to the live keybinds and back.

![The Depth wallpaper in the dark and light themes](docs/media/wallpaper.jpg)

**The companion app.** Every desktop module as a touch surface. Each tab is a
module you can switch off, and runs nothing on the desktop until it is opened:
Activity, Mixer, Task, Bluetooth, AirDrop, Voice, Desktop, Music, Clipboard,
Palette, Dial and Snapshots.

![A tour of the companion app: Activity, AirDrop, Palette, Dial and Snapshots](docs/media/companion-tour.gif)

| | |
|---|---|
| ![The companion app's Dial tab in light mode, open on Display](docs/media/companion.png) | ![The companion app's Glance tab in light mode, and the AirDrop, Updates and Snapshots tabs in dark mode](docs/media/companion-tabs.png) |

**And the rest.** **Print** captures a region, **Ctrl+Print** copies the text
in it, and **Super+Print** asks your agent about it; **Super+Ctrl+V** is the
clipboard history. Apps reopen on their workspaces at the next login. With
the `gaming` module, a fullscreen game switches the machine to its
performance profile and pauses background work until it exits. With
`toss`, iPhones, iPads and Macs nearby send to the desktop and receive
from it.

| | |
|---|---|
| ![Power settings](docs/media/power.png) **Power** (module `power`): profiles and sleep when idle, here in the light theme | ![Bluetooth](docs/media/bluetooth.png) **pair**, Bluetooth, here in the light theme |
| ![Keybinds](tools/crates/backdrop/preview.png) **backdrop**, the keybind wallpaper, one key from Depth | ![Voice](tools/crates/scope/preview.png) **scope**, speaking a reply |

Every tool is documented in [`tools/`](tools/README.md).

## Install

**With the installer** (recommended): download the ISO from the latest
[release](https://github.com/abzu-studio/agent-os/releases), write it to a USB
stick, boot it with Secure Boot off, and follow the screens. It sets up the
disk (btrfs, snapshots, Limine), detects your hardware, and installs
everything below for you. See [Installer](docs/installer.md), also for
unattended installs.

**On an existing Arch install:** an x86-64 PC with UEFI and a fresh Arch
Linux. In `archinstall`, choose the Limine bootloader, btrfs, NetworkManager,
zram, your time zone, and a user in `wheel`. Then, logged in as that user:

```sh
sudo pacman -S --needed git
git clone https://github.com/abzu-studio/agent-os ~/agent-os   # any path works
~/agent-os/install.sh
~/agent-os/scripts/snapshots   # optional: snapshots and boot rollback
reboot
```

**First steps.** Log in at the ly screen. The first login opens a short
setup (Wi-Fi, your AI agent, modules, light or dark, the companion app,
backups); skip it any time, and change everything later in Dial. Then:

| Keys | Does |
|---|---|
| **Super+K** | Command palette (**Super+R** opens it on apps) |
| **Super+Space** | Talk to Agent OS |
| **Super+H** | Every keybind |
| **Super+I** | Dial |
| **Super+N** | Notification center |
| **Super+Shift+N** | Show or hide the live cards |
| **Super+Shift+W** | Wallpaper: Depth or the keybinds |
| **Super+L** | Lock (also after 5 idle minutes, never under a fullscreen game or video) |

To pair the companion app, open the address in Dial, Companion (or
`deck url`) on your tablet or laptop and type the code the desktop shows.

**Update** with `agent-os update` (module `updates`: a snapshot first, a
changelog, and rollback if the desktop stops starting; see
[Updates](docs/updates.md)), or by hand with
`git -C ~/agent-os pull && ~/agent-os/install.sh`. `install.sh` is idempotent
and safe to re-run at any time; it never touches the bootloader.

## Modules and hosts

Optional features are modules. Turn them on in Dial (**Super+I**,
Modules), or in a host file, `hosts/<name>/host.conf`, picked once:

```sh
# hosts/my-pc/host.conf
MODULES=(gaming backup)
```

```sh
AOS_HOST=my-pc ~/agent-os/install.sh   # remembered for later runs
```

| Module | Adds |
|---|---|
| `welcome` | The first-run setup at the first login, on the desktop and in the companion app. On by default |
| `gaming` | Steam (sharp at any scale, the 32-bit driver for your GPU), low-latency game rules (tearing, direct scanout), NTSYNC, auto game mode (performance profile while a game runs), Epic Games Launcher; optional [anti-cheat boot](docs/gaming.md) |
| `updates` | One-command updates (`agent-os update`, Dial, the companion app) with a snapshot first, a changelog, a daily check and a bar indicator; rolls itself back if the desktop doesn't start after it ([guide](docs/updates.md)) |
| `backup` | Encrypted daily [restic](https://restic.net) backups of your home folder, Secure Boot keys and saved networks, to a drive, a server or the cloud. Set up and run from Dial; `scripts/backup restore` after a reinstall |
| `power` | Power profiles (saver, balanced, performance) and sleep when idle, from Dial, the bar's gauge or the companion app, with no daemon ([guide](docs/power.md)) |
| `slate` | [Slate](tools/crates/slate/README.md): a desktop on every empty workspace, as on Windows: your files, folders and app shortcuts on a grid you arrange by dragging; open, rename, trash; drag files out to any app or drop them in; free workspaces where windows float (**Super+Shift+V**); companion tab |
| `trellis` | [Trellis](tools/crates/trellis/README.md): your files as a living graph (**Super+G**): folders open into their files as you click, drag and zoom like a map of your disk; shares on the network (SMB, SFTP, WebDAV, FTP) found by mDNS or saved, passwords in the keyring; companion tab |
| `tune` | YouTube Music without a browser (`tune`, **Super+Y**, companion tab) |
| `post` | [Post](tools/crates/post/README.md), agent first: **Super+O** opens a brief of what needs you, then one thread at a time, all mail with search one key away; your agent briefs and drafts when you ask, you hold to send, nothing goes out on its own. IMAP/SMTP, Gmail and Outlook sign-in, passwords in the keyring, companion tab |
| `beam` | [Beam](tools/crates/beam/README.md): record the screen and stream live (RTMP, RTMPS, SRT) on the GPU's own encoder (NVENC, VA-API), both at once; **Super+Shift+R** records, **Super+Shift+L** goes live, **Super+Shift+M** marks, **Super+Shift+C** switches scenes (screen, camera, image and colour layouts drawn on the GPU), also from the palette; it marks and switches scenes on its own as your agent works, can show the agent's live state on the video, and cuts highlight clips from the marks, REC/LIVE in the bar, companion tab. One CLI your agent can drive, and marks for the moments that matter |
| `toss` | [Toss](tools/crates/toss/README.md): AirDrop with iPhones, iPads and Macs nearby, both ways: receive for 10 minutes with Accept/Decline, send from Dolphin's right-click menu, companion tab. Needs a [supported Wi-Fi card](https://github.com/t4t5/owly#supported-hardware) |
| `1password` | 1Password app, CLI and SSH agent for ssh and git ([guide](docs/1password.md)) |
| `a11y` | Accessibility: larger text, high contrast, reduced motion and colour-blind safe colours in every Agent OS tool, GTK app and the companion app, and the Orca screen reader (**Super+Alt+S**). Every panel works from the keyboard ([guide](docs/accessibility.md)) |
| `nopasswd` | sudo without a password, for unattended agents. Off by default; understand the risk first |

Hardware is detected, not configured ([how](docs/hardware.md)): the right
NVIDIA driver for the card's generation (open modules, driver 580 for GTX 10
and older, or nouveau), AMD and Intel GPUs, hybrid laptops, CPU microcode,
every screen at its fastest refresh rate, and on laptops the battery and lid.
Nothing for hardware you don't have is installed. A host can override monitors
in `hosts/<name>/hypr.lua` (Dial writes it for you); see
[`hosts/workstation`](hosts/workstation) for an example. With no host, you get
the distro defaults.

Not automated: downloading the Epic Games Launcher AppImage to
`~/Applications`, and signing in to your apps.

## Maintenance

- **Drift.** `scripts/drift` lists every package or config that differs from
  the repo. No output means the machine matches.
- **Health.** `scripts/check` adds service and config checks and prints only
  problems (`scripts/lean` holds every service to the on-demand rule);
  `scripts/check --clean` also installs this tree into a fresh Arch VM and boots
  it to the desktop (`scripts/vmtest`), as CI does on every change.
- **Performance.** `scripts/perf` shows what the idle desktop costs. CI fails any
  change that goes over the [performance budgets](docs/performance.md).
- **Updates.** `agent-os update`, or Dial, Updates. `agent-os update
  rollback` puts the earlier versions back. See [Updates](docs/updates.md).
- **Rollback.** Restart and pick a snapshot under *Snapshots* in the boot menu.
  See [Snapshots](docs/snapshots.md).
- **Restore.** After a reinstall, `scripts/backup restore` brings back your
  files from the last backup.

## Documentation

The full guide is at **[abzu-studio.github.io/agent-os](https://abzu-studio.github.io/agent-os/)**:
[install](docs/install.md), [first steps](docs/first-steps.md),
[keybindings](docs/keybindings.md), [modules](docs/modules.md),
[agents](docs/agents.md), [the companion app](docs/companion.md) and
[troubleshooting](docs/troubleshooting.md). Also:

- [Roadmap](https://abzu-studio.github.io/agent-os/roadmap/): a live map of every area and where its work stands, from ideas to released
- [Installer](docs/installer.md): the bootable ISO, what it sets up, unattended installs
- [Architecture](docs/architecture.md): layers, install flow, runtime model, tools
- [Snapshots](docs/snapshots.md): snapshots before every update, rollback from the boot menu
- [Updates](docs/updates.md): one-command updates, the boot check and automatic rollback
- [Gaming](docs/gaming.md): the gaming module, auto game mode and the anti-cheat boot
- [Power](docs/power.md): power profiles, sleep when idle, suspend on NVIDIA
- [Accessibility](docs/accessibility.md): text size, contrast, motion, colours, the screen reader, the keyboard
- [1Password](docs/1password.md): the app, CLI and SSH agent
- [Themes](themes/README.md): palettes, templates, light and dark on a schedule
- [Tools](tools/README.md): the Rust workspace and every crate

## Releases

Weekly and calendar-versioned (`vYYYY.MM.DD`), cut every Monday with notes
generated from merged pull requests, sorted into features, fixes, performance
and companion app. Quiet weeks are skipped. See
[Releases](https://github.com/abzu-studio/agent-os/releases).

Every tool also ships on its own: `abzu-studio/mini-releases-<tool>` (for
example [mini-releases-fader](https://github.com/abzu-studio/mini-releases-fader))
mirrors its folder, with its page and a signed x86-64 build whenever it
changed in a release.

## Contributing

Issues and pull requests are welcome. Start with
[CONTRIBUTING.md](docs/CONTRIBUTING.md), which explains the layers (base, hardware,
module, host) every change is sorted into, and follow the
[code of conduct](CODE_OF_CONDUCT.md). Report security issues privately as
described in [SECURITY.md](SECURITY.md).

Screenshots are the tools' own renders (`--preview`) and the companion app's
own pages, staged on the Depth wallpaper with fictional demo data only.

## License and credits

[MIT](LICENSE). Built on [Arch Linux](https://archlinux.org),
[Hyprland](https://hyprland.org), [PipeWire](https://pipewire.org) and
[Claude Code](https://claude.com/claude-code). Theme palettes other than
Agent OS's own come from [Omarchy](https://github.com/basecamp/omarchy) (MIT),
which also inspired much of the desktop's UX.
