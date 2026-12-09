# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

Agent OS is a personal Arch Linux setup that will evolve into an agentic OS.
The repo is the source of truth for configs, scripts and custom tooling.

Current stack: Arch Linux, Limine bootloader, ly display manager, Hyprland
(Wayland), Brave browser, Claude Code via the native installer.
The machine clones this repo to `~/projects/agent-os`.

## How to work here

- **Performance is the top priority.** Prefer the fastest, leanest option.
  Justify any new dependency, daemon or background service. Note startup
  time, memory and CPU impact when it matters.
- **No idle services.** Nothing runs that isn't needed. What is needed starts
  on demand (socket, D-Bus, path or device activation) and exits when idle
  where the program allows. Unit state lives in `dotfiles/units.txt`; never
  `systemctl enable` by hand. Custom daemons follow aospad: socket-activated,
  exit after a quiet minute.
- **Lightweight tooling.** Prefer small single-purpose tools over large
  frameworks. Avoid Electron and heavy runtimes.
- **Rust first.** Write custom tools, CLIs, daemons and APIs in Rust.
  Use release builds with LTO for anything that ships. Shell is fine for
  short glue scripts.
- **Arch native.** Use pacman packages first, then the AUR. Track installed
  packages in the repo so the system can be rebuilt.
- **Reproducible.** Configs live in this repo and are linked into place;
  never edit system files without recording the change here.
- **Safe changes.** Do not touch the bootloader, kernel parameters or
  display manager config without explaining the change and a rollback.

## Layout

- `install.sh` turns a fresh Arch into this system; idempotent, steps
  `packages`, `links`, `tools`. Never touches boot.
- `dotfiles/manifest.txt` maps each config to its target: `link` (symlink)
  or `copy` (sudo outside ~).
- `dotfiles/units.txt` the enable/disable/mask/D-Bus-only state of every unit
  that differs from the package default; `install.sh units` applies it.
- `packages/*.txt` by source: `pacman`, `cachyos`, `aur`, and `secureboot`
  (installed only by `scripts/secureboot`, which owns every boot change).
- `tools/` Rust workspace; every crate in `tools/crates/` is built and installed.
  A crate with a GUI ships `<crate>.desktop` in its folder so `install.sh`
  links it into the app launcher.
- `scripts/drift` shows what differs between the machine and the repo.

Anything installed or configured by hand must land in these files, or a
rebuild will not have it. Check with `scripts/drift`.
