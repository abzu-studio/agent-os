# Agent OS

An Arch-based Linux distro: agentic-AI first, obsessively optimized, installed on top of a clean Arch with one command.

## Base system

- **Distro:** Arch Linux (clean install)
- **Bootloader:** Limine
- **Display manager:** ly
- **Compositor:** Hyprland (Wayland)
- **Browser:** Brave
- **Agent:** Claude Code (native installer)

## Principles

- Performance first. Measure before and after every change.
- Lightweight by default. No heavy daemons, no bloat, minimal dependencies.
- Rust for custom tools, services and APIs.
- Everything reproducible from this repo.

## Layout

| Path        | What lives there |
|-------------|------------------|
| `install.sh` | Fresh Arch to Agent OS, idempotent |
| `dotfiles/` | Configs; `manifest.txt` says where each one goes |
| `packages/` | Base lists by source (`pacman`, `cachyos`, `aur`), one list per hardware or module layer, `secureboot` |
| `hosts/`    | Per-machine choices: time zone, modules, monitor overrides |
| `tools/`    | Rust workspace: `aosbar` (top bar), `aosmix` (mixer), `aospad` (iPad companion), `keywall` (keybind wallpaper) |
| `themes/`   | Omarchy-format palettes; `scripts/theme` switches (default `tokyo-night`) |
| `scripts/`  | `secureboot` (boot + Fortnite EAC), `drift`, `theme`, `keybinds`, `fortnite-tune` |

## Install on a fresh Arch

Base install with `archinstall`: Limine bootloader, btrfs, NetworkManager, your user in
`wheel`, zram on. Then, logged in as that user:

```sh
sudo pacman -S --needed git
git clone https://github.com/abzu-studio/agent-os ~/agent-os   # any path works
~/agent-os/install.sh      # distro + detected GPU/CPU drivers, configs, Rust tools, Claude Code
reboot
```

## Layers

| Layer | Where | Applied when |
|-------|-------|--------------|
| Base | `dotfiles/`, `packages/{pacman,cachyos,aur}.txt`, `tools/` | always |
| Hardware | `packages/{gpu,cpu}-*.txt` | detected: NVIDIA, AMD or Intel GPU; Intel or AMD CPU |
| Module | `packages/<module>.txt`, `dotfiles/hypr/<module>.lua`, manifest lines tagged `<module>`, crates with a `layer` file | the host opts in |
| Host | `hosts/<name>/host.conf`, `hosts/<name>/hypr.lua` | `AOS_HOST=<name> install.sh`, remembered |

Modules: `gaming` (low-latency Hyprland rules, NTSYNC, performance CPU EPP, Epic launcher;
then `scripts/secureboot` for Secure Boot and the Fortnite EAC kernel, NVIDIA only for now),
`1password` (app, CLI, SSH agent for ssh and git), `nopasswd` (sudo without a password,
for unattended agents), `music` (YouTube Music through `aosmusic`: SUPER+Y search, iPad tab),
`lens` (Hyprland's glass lens behind the blurred bar, panels and cards: edges that bend
and split the colours behind them; the cards thin their tint so it shows).

A host file is a few lines, e.g. `hosts/jay-desktop/host.conf`:

```sh
ZONE=America/Puerto_Rico
MODULES=(gaming 1password nopasswd)
```

Not automated: the Epic Games Launcher AppImage (download it to `~/Applications`) and
sign-ins (1Password, Brave, Claude). Versions are whatever Arch ships that day; the EAC
kernel's `nvidia-utils`/`systemd` pins are respected, never forced.

## Keep it in sync

`scripts/drift` prints every package or config that differs from the repo; no output means
the machine matches. Configs are symlinks into this checkout, so edits land here directly.

`scripts/check` adds lean-service and config checks and prints only problems;
`scripts/check --clean` also proves a clean install in an Arch container.
