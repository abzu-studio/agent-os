# Agent OS

A clean Arch Linux install that grows, piece by piece, into a personal agentic OS.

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
| `packages/` | Package lists by source: `pacman`, `cachyos`, `aur`, `secureboot` |
| `tools/`    | Rust workspace: `aosbar` (top bar), `aosmix` (mixer), `aospad` (iPad companion), `keywall` (keybind wallpaper) |
| `themes/`   | Omarchy-format palettes; `scripts/theme` switches (default `tokyo-night`) |
| `scripts/`  | `secureboot` (boot + Fortnite EAC), `drift`, `theme`, `keybinds`, `fortnite-tune` |

## Install on a fresh Arch

Base install with `archinstall`: Limine bootloader, btrfs, NetworkManager, user `jserrano`
in `wheel`, zram on. Then, logged in as that user:

```sh
sudo pacman -S --needed git github-cli
gh auth login                      # the repo is private
gh repo clone abzu-studio/agent-os ~/projects/agent-os
~/projects/agent-os/install.sh    # packages, services, configs, Rust tools, Claude Code
reboot
~/projects/agent-os/scripts/secureboot   # optional: Secure Boot + Fortnite; re-run until done
```

Not automated: the Epic Games Launcher AppImage (download it to `~/Applications`) and
sign-ins (1Password, Brave, Claude). Versions are whatever Arch ships that day; the EAC
kernel's `nvidia-utils`/`systemd` pins are respected, never forced.

## Keep it in sync

`scripts/drift` prints every package or config that differs from the repo; no output means
the machine matches. Configs are symlinks into this checkout, so edits land here directly.
