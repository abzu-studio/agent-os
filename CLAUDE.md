# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

Claude OS is a personal Arch Linux setup that will evolve into an agentic OS.
The repo is the source of truth for configs, scripts and custom tooling.

Current stack: Arch Linux, Limine bootloader, ly display manager, Hyprland
(Wayland), Brave browser, Claude Code via the native installer.
The machine clones this repo to `~/projects/claude-os`.

## How to work here

- **Performance is the top priority.** Prefer the fastest, leanest option.
  Justify any new dependency, daemon or background service. Note startup
  time, memory and CPU impact when it matters.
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

- `dotfiles/`  configs; `manifest.txt` maps each repo path to its target.
  `user` entries are symlinked, `system` entries (ly, Limine) are reference
  copies only and are never installed by a script.
- `packages/`  `pacman.txt` (`pacman -Qqen`) and `aur.txt` (`pacman -Qqem`)
- `tools/`     Rust Cargo workspace; each crate in `tools/crates/` is a member
- `scripts/`   `capture.sh` (machine to repo), `bootstrap.sh` (repo to
  machine, idempotent), `lib.sh` (shared helpers)

To track a new config: add a line to `dotfiles/manifest.txt`, run
`scripts/capture.sh --dotfiles`, then `scripts/bootstrap.sh --links`.
