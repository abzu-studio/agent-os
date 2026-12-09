# Claude OS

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
| `dotfiles/` | Configs, linked into place per `dotfiles/manifest.txt` |
| `packages/` | `pacman.txt` and `aur.txt` package lists |
| `tools/`    | Rust Cargo workspace for custom tools and APIs |
| `scripts/`  | `capture.sh` (machine to repo) and `bootstrap.sh` (repo to machine) |

## Getting started

```sh
git clone git@github.com:abzu-studio/claude-os.git ~/projects/claude-os
cd ~/projects/claude-os

# First time: pull the live machine state into the repo, review, commit.
scripts/capture.sh
git diff            # check for secrets, prune package lists
git add -A && git commit -m "Capture current system"

# Rebuild (or re-sync) a machine from the repo. Safe to re-run.
scripts/bootstrap.sh --dry-run
scripts/bootstrap.sh
```

`bootstrap.sh` takes `--packages`, `--links`, `--tools` and `--dry-run`.
Existing configs are moved to `<name>.bak.<timestamp>` before linking.
Bootloader and display manager files are captured for reference under
`dotfiles/system/` but never installed by a script.
