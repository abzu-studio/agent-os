# Agent OS

[![CI](https://github.com/abzu-studio/agent-os/actions/workflows/ci.yml/badge.svg)](https://github.com/abzu-studio/agent-os/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/abzu-studio/agent-os)](https://github.com/abzu-studio/agent-os/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

An Arch-based Linux distribution built around AI agents and obsessively
optimized. One command turns a clean Arch install into a fast, minimal
Hyprland desktop where Claude is a first-class part of the system, and
everything the desktop needs is a small Rust tool, not a framework.

![Agent OS: the task manager and Bluetooth panel tiled under the top bar](docs/media/desktop.png)

## Highlights

- **Agent-first.** Claude Code is installed and kept current. Hold
  **Super+Space** and talk: `aosvoice` transcribes on your own machine, acts on
  the desktop through an MCP server, and answers aloud.
- **Lean by design.** No idle services: everything starts on demand and exits
  when idle. The top bar idles at about 4 MB and wakes once a minute.
- **A desktop of small Rust tools.** Bar, mixer, Bluetooth, task manager,
  now-playing cards and a keybind wallpaper, each software-rendered with no
  toolkit, sharing one liquid-glass design language.
- **A companion app.** `aospad` turns any phone, tablet or browser into a
  touch control surface for every desktop module, served from your machine
  over the LAN.
- **Secure by default.** A glass lock screen (**Super+L**, or after 5 idle
  minutes, never under a fullscreen game or video) that turns the screens off,
  and a firewall that lets in only the companion app, from the local network.
- **Hardware-aware.** GPU and CPU drivers are detected and installed;
  optional modules add gaming, 1Password and more.
- **Updates you can undo.** Every update and install takes a btrfs snapshot,
  and each one is in the boot menu: a bad update is a restart away from gone.
- **Reproducible.** The repo is the source of truth. `scripts/drift` shows
  anything on the machine that differs from it.

## Tour

**Talk to it.** Light runs along the screen's edges while Agent OS listens,
thinks and acts, with the reply as a caption.

![Voice control: listening, thinking, acting and answering](docs/media/voice.gif)

**Light and dark.** Every tool, the terminal, GTK and Qt apps, browsers and the
companion app follow the theme, on a schedule or with Super+Shift+T.

![The desktop switching between the light and dark themes](docs/media/light-dark.gif)

**A real mixer.** Virtual strips and buses on PipeWire, with noise
suppression, EQ and per-app routing.

![aosmix, the mixer](tools/crates/aosmix/preview.png)

**The companion app.** Every desktop module as a touch surface, here the mixer
on a tablet.

![The companion app's mixer tab on a tablet](docs/media/companion.png)

| | |
|---|---|
| ![Top bar](tools/crates/aosbar/preview.png) **aosbar**, the top bar | ![Now playing](tools/crates/aoslive/preview.png) **aoslive**, now-playing cards |
| ![Task manager](tools/crates/aostop/preview.png) **aostop**, the task manager | ![Keybinds](tools/crates/keywall/preview.png) **keywall**, the keybind wallpaper |

Every tool is documented in [`tools/`](tools/README.md).

## Install

You need an x86-64 PC with UEFI and a fresh Arch Linux install. With
`archinstall`, choose the Limine bootloader, btrfs, NetworkManager, zram, your
time zone, and a user in `wheel`. Then, logged in as that user:

```sh
sudo pacman -S --needed git
git clone https://github.com/abzu-studio/agent-os ~/agent-os   # any path works
~/agent-os/install.sh
~/agent-os/scripts/snapshots   # snapshots and boot rollback (btrfs)
reboot
```

Log in at the ly screen. **Super+K** opens the command palette (apps, windows,
settings, keybinds, files, ask Claude; **Super+R** opens it on apps);
**Super+H** shows every keybind; **Super+Space** talks to Agent OS. To pair the
companion app, run `aospad url` and open the address on your phone or tablet.

`install.sh` is safe to re-run at any time. Update with
`git -C ~/agent-os pull && ~/agent-os/install.sh`.

## Modules and hosts

Optional features are modules. Turn them on in a host file,
`hosts/<name>/host.conf`, and pick it once:

```sh
# hosts/my-pc/host.conf
MODULES=(gaming 1password)
```

```sh
AOS_HOST=my-pc ~/agent-os/install.sh   # remembered for later runs
```

| Module | Adds |
|---|---|
| `gaming` | Low-latency game rules (tearing, direct scanout), NTSYNC, performance CPU energy preference, Epic Games Launcher; optional [anti-cheat boot](docs/gaming.md) |
| `1password` | 1Password app, CLI and SSH agent for ssh and git ([guide](docs/1password.md)) |
| `music` | YouTube Music without a browser (`aosmusic`, Super+Y, companion tab) |
| `backup` | Encrypted daily [restic](https://restic.net) backups of your home folder, Secure Boot keys and saved networks, to a drive, a server or the cloud; games and caches are skipped. Set up and run from Settings; `scripts/backup restore` after a reinstall |
| `nopasswd` | sudo without a password, for unattended agents. Off by default; understand the risk first |

Settings (Super+I) turns modules on and off and saves monitor modes to the
host for you, and makes a host for this machine if there is none yet.

A host can also override monitors in `hosts/<name>/hypr.lua`; see
[`hosts/workstation`](hosts/workstation) for an example. With no host, you get
the distro defaults.

Not automated: downloading the Epic Games Launcher AppImage to
`~/Applications`, and signing in to your apps.

## Keeping in sync

- `scripts/drift` lists every package or config that differs from the repo. No
  output means the machine matches.
- `scripts/check` adds service and config checks and prints only problems;
  `scripts/check --clean` also proves a clean install in an Arch container.

## Documentation

- [Architecture](docs/architecture.md): layers, install flow, runtime model, tools
- [Snapshots](docs/snapshots.md): snapshots before every update, rollback from the boot menu
- [Gaming](docs/gaming.md): the gaming module and the anti-cheat boot
- [Themes](themes/README.md): palettes, templates, light and dark on a schedule
- [Tools](tools/README.md): the Rust workspace and every crate

## Releases

Weekly, calendar-versioned (`vYYYY.MM.DD`), with notes generated from merged
pull requests. See [Releases](https://github.com/abzu-studio/agent-os/releases).

## Contributing

Issues and pull requests are welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md);
report security issues as described in [SECURITY.md](SECURITY.md).

Screenshots are rendered from each tool's `--preview` mode with demo data.

## License

[MIT](LICENSE). Theme palettes other than Agent OS's own come from
[Omarchy](https://github.com/basecamp/omarchy) (MIT).
