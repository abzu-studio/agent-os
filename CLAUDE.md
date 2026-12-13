# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this is

Agent OS is an Arch-based Linux distro: agentic-AI first and obsessively
optimized. Anyone can clone it anywhere on a clean Arch install and run
`install.sh`. The repo is the source of truth for configs, scripts and tooling.

Current stack: Arch Linux, Limine bootloader, ly display manager, Hyprland
(Wayland), Brave browser, and an AI agent as a module: Claude Code (native
installer) by default, or Codex, Gemini CLI or any agent in `dotfiles/agents.txt`.
Agent-aware features ask the registry (`tools/crates/roster`), never name one agent.
The repo can live anywhere; `~/.config/agent-os/repo` links to it.

## How to work here

- **Distro first.** Everything you add is for every user unless it can't be.
  Before you commit, sort each change into one layer:
  - **Base** (`dotfiles/`, `packages/{pacman,cachyos}.txt`, `tools/`):
    what every Agent OS install gets. No user names, home paths, IPs, time
    zones, monitor names or modes, or vendor-specific drivers here.
  - **Hardware** (`packages/gpu-*.txt`, `cpu-*.txt`, `dotfiles/hypr/<layer>.lua`,
    manifest lines tagged with the layer): detected by `scripts/hardware`,
    tested on fake machines by `tests/hardware`. Add detection and a test
    case rather than assuming this machine's parts.
  - **Module** (opt-in feature such as `gaming`, `1password`, `nopasswd`):
    `packages/<module>.txt`, manifest lines tagged `<module>`,
    `dotfiles/hypr/<module>.lua`, `on <module>` checks in scripts, and a
    `layer` file in a crate that only that module installs.
  - **Host** (`hosts/<name>/host.conf`, `hosts/<name>/hypr.lua`): one
    machine's choices only: modules, monitor overrides. Keep it tiny.
    The time zone is the installer's job (archinstall), never the repo's.
  Never write a literal `/home/<user>` or a username; use `$HOME`, `~` or `$USER`.
  Secrets, tokens and keys never go in the repo.
- **Performance is the top priority.** Prefer the fastest, leanest option.
  Justify any new dependency, daemon or background service. Note startup
  time, memory and CPU impact when it matters.
- **No idle services.** Nothing runs that isn't needed. What is needed starts
  on demand (socket, D-Bus, path or device activation) and exits when idle
  where the program allows. Unit state lives in `dotfiles/units.txt`; never
  `systemctl enable` by hand. Custom daemons follow deck: socket-activated,
  exit after a quiet minute.
- **Lightweight tooling.** Prefer small single-purpose tools over large
  frameworks. Avoid Electron and heavy runtimes.
- **The companion app is part of every feature.** deck (`tools/crates/deck`)
  is the companion app (any phone, tablet or browser): a feature you add or
  change on the desktop (a module, a setting, a look) lands on its companion
  tab in the same PR, or gets one.
- **Rust first.** Write custom tools, CLIs, daemons and APIs in Rust.
  Use release builds with LTO for anything that ships. Shell is fine for
  short glue scripts.
- **Arch native.** Use pacman packages first, then the AUR. Track installed
  packages in the repo so the system can be rebuilt.
- **Reproducible.** Configs live in this repo and are linked into place;
  never edit system files without recording the change here.
- **Safe changes.** Do not touch the bootloader, kernel parameters or
  display manager config without explaining the change and a rollback.

## A public product

The repo is public and every change ships to strangers. Follow
`docs/CONTRIBUTING.md`:
- Frame every change as a product feature for any user, never as one
  person's setup: name things by what they do (`game-low-latency`, not after
  one game), and put one machine's choices only in `hosts/`.
- PR titles `area: what changes`; descriptions written for a public reader
  (what changes for users and why), from the PR template; label each PR
  `feature`, `fix`, `performance` or `companion`.
- No personal names, hardware, notes or session logs in code, comments,
  docs or commit messages.

## Layout

- `install.sh` turns a fresh Arch into this system; idempotent, steps
  `packages`, `links`, `tools`. Never touches boot.
- `dotfiles/manifest.txt` maps each config to its target: `link` (symlink)
  or `copy` (sudo outside ~), and an optional 4th column naming its layer.
- `hosts/<name>/` per-machine choices; `AOS_HOST=<name> ./install.sh` picks one
  once (remembered in `~/.config/agent-os/host`). No host = distro defaults.
- `dotfiles/units.txt` the enable/disable/mask/D-Bus-only state of every unit
  that differs from the package default; `install.sh units` applies it.
- `packages/*.txt`: the base by source (`pacman`, `cachyos`), one list
  per hardware or module layer, `<a>+<b>.txt` for two layers together
  (`gaming+gpu-amd`), and `secureboot`
  (module `gaming`; installed only by `scripts/secureboot`) and `snapshots`
  (installed only by `scripts/snapshots`). These two scripts own every boot change.
  `vmtest` is installed only by `scripts/vmtest`.
- `tools/` Rust workspace; every crate in `tools/crates/` is built and installed,
  except one whose `layer` file names a layer that is off; one deleted or
  switched off is uninstalled.
  A crate with a GUI ships `<crate>.desktop` in its folder so `install.sh`
  links it into the app launcher.
- `tools/crates/<tool>/macos/` (optional): the tool's macOS app: its page
  (`App.tsx`) on the Liquid Glass React kit, shown by the system's WebKit, and a
  small native shell (`App.swift`) over the tool's own binary (`--feed` JSON).
  Shared: `tools/macos/Kit.swift` and `tools/macos/web` (page shell in the kit's
  own look, not Instrument; the kit is fetched at the commit pinned in `web/kit`). Built by
  `scripts/macos-app` (CI job `macos`), shipped as `<tool>-macos.dmg` on its
  mirror. The OS itself stays Instrument.
- `scripts/mini-releases` (CI only) mirrors each crate with a README to
  `abzu-studio/mini-releases-<crate>` and gives it signed standalone releases;
  its README is that repo's page, so write it for someone using only that tool.
- `scripts/drift` shows what differs between the machine and the repo.
- `.github/workflows/release.yml` cuts a `vYYYY.MM.DD` GitHub release every
  Monday 13:00 UTC with notes from merged PRs, sorted by label
  (`.github/release.yml`); skips weeks with no new commits.
- `.github/workflows/ci.yml` runs `cargo fmt --check`, clippy (`-D warnings`), tests, shellcheck,
  a Lua syntax check and repo rules (manifest sources, known layer tags, valid
  `units.txt`, no home paths, listed packages exist) on every PR. Keep it green.
- `scripts/check` prints only problems: drift, units enabled outside `units.txt`,
  failed units, a broken Hyprland config. `--clean` adds `scripts/vmtest`: a
  fresh Arch VM installs this tree twice, passes `scripts/check`, then reboots and
  logs in to the desktop. CI runs it on every PR (job `install`, distro defaults and
  every module), and there holds the idle desktop to `tests/budgets.txt`
  (`scripts/perf`: boot, login, memory, CPU, wakeups, binary sizes). A new resident
  program or a heavier tool needs its budget line changed in the same PR, with a reason.

- Supply chain (`docs/supply-chain.md`): release tags are SSH-signed
  (`.github/release-signers`) and `agent-os update` installs only signed ones; an
  AUR package's list line pins a reviewed commit (`name <commit>`, built by
  `install.sh` with makepkg, no AUR helper; move it with `scripts/aur bump` and put
  the diff in the PR); Actions are pinned by SHA; `tools/deny.toml` runs in CI;
  commits on this repo's branches must be authored by `.github/authors`.

Anything installed or configured by hand must land in these files, or a
rebuild will not have it. Check with `scripts/drift`.
