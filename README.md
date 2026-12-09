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

## Getting started

```sh
git clone git@github.com:abzu-studio/claude-os.git ~/projects/claude-os
cd ~/projects/claude-os
claude
```
