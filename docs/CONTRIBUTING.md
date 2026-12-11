# Contributing to Agent OS

Thanks for helping. Agent OS is a distro: every change ships to every install,
so it has to work on machines that aren't yours. Read
[docs/architecture.md](architecture.md) first; it is short.

## Ground rules

- **Performance first.** Prefer the fastest, leanest option. A new package,
  daemon or service needs a reason, and its memory, CPU and startup cost go in
  the pull request. CI holds every change to the
  [performance budgets](performance.md): a program that runs in the session
  needs a line in `tests/budgets.txt`.
- **No idle services.** What must run starts on demand (socket, D-Bus, path or
  device activation) and exits when idle. Unit state goes in
  `dotfiles/units.txt`, never `systemctl enable` by hand. `scripts/lean` enforces
  it: an enabled service that stays running needs `# resident: <why>` on its
  line, and a timer that fires more than twice a day or wakes from sleep needs
  `# wakes: <why>`.
- **Rust for custom tools**, shell for short glue. No Electron or heavy runtimes.
- **Arch native.** pacman first, then the AUR. Every package is listed in `packages/`;
  an AUR package is pinned to a reviewed commit ([supply chain](supply-chain.md)).
- **The companion app is part of every feature.** A desktop feature lands on its
  `aospad` tab in the same pull request, or gets one.
- **No leftovers.** Whatever a change replaces (code, packages, configs, units,
  binaries) is removed in the same pull request.
- **Nothing personal.** No user names, home paths, IPs, time zones, monitor
  names or secrets outside `hosts/`. Use `$HOME`, `~` and `$USER`.
- **Boot is special.** Changes to the bootloader, kernel parameters or display
  manager explain why and document a rollback.

## Where a change goes

Sort every change into one layer (see the architecture doc):
**base** for everyone, **hardware** when it depends on detected parts (add
detection to `scripts/hardware` and a case to `tests/hardware` instead of
assuming), a
**module** when it is opt-in, or a **host** file for one machine's choices.

## Development

```sh
git clone https://github.com/abzu-studio/agent-os && cd agent-os
./install.sh links tools                         # apply configs, build and install the tools; restarts a changed bar, cards or wallpaper
cd tools && cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
shellcheck -x -S warning install.sh scripts/*   # shell scripts
scripts/check                                    # prints only problems: drift, services, Hyprland config
scripts/lean wakeups                             # on an idle desktop: anything waking more than once a second
scripts/perf                                     # what the idle desktop costs: boot, memory, CPU, wakeups, sizes
scripts/check --clean                            # plus a fresh install booted to the desktop in a VM (slow)
```

CI runs rustfmt, clippy, the tests, shellcheck, a Lua syntax check of the Hyprland
config, and repo rules on every pull request: manifest sources exist, layer tags are
known layers, `units.txt` lines are valid, no idle services (`scripts/lean repo`), no
`/home/<user>` paths, every listed package exists (Arch, `[cachyos]` or the AUR, as its
list says), AUR pins are full commits, `cargo deny` (advisories, licenses, sources) and,
on this repository's own branches, commit authors listed in `.github/authors`. It also
installs the change into a fresh Arch VM and boots it to the desktop (`scripts/vmtest`),
once with the distro defaults and once with every module on; the job keeps the login
and desktop screenshots as an artifact. There it measures the idle desktop with
`scripts/perf` and fails when anything goes over its line in `tests/budgets.txt` (see
[Performance](performance.md)); the numbers are on the run's summary page.

## Commits and pull requests

- **Title:** `area: what changes`, imperative and specific, e.g.
  `aosmix: add a mute key` or `install: skip the AUR when offline`. The area
  is a crate, `hypr`, `install`, `themes`, `docs`, `ci` and so on.
- **Description:** what changes for someone running Agent OS and why, written
  for a reader who wasn't in the discussion. Fill in the template.
- **Labels** sort the release notes: `feature`, `fix`, `performance`, `companion`;
  `skip-changelog` leaves a pull request out.
- One focused change per pull request. Squash-merge keeps `main` linear.

## Releases

Agent OS uses calendar versioning. Every Monday at 13:00 UTC, if `main` has
changed, a GitHub release `vYYYY.MM.DD` is tagged with notes generated from the
merged pull requests. The tag is signed by the release key, and `agent-os update`
installs only signed releases ([supply chain](supply-chain.md)).
Each tool that changed also gets a signed standalone release on its mirror,
`abzu-studio/mini-releases-<tool>`; send its issues and pull requests here.

## Conduct and security

Everyone here follows the [code of conduct](https://github.com/abzu-studio/agent-os/blob/main/CODE_OF_CONDUCT.md). Report
vulnerabilities privately as described in [SECURITY.md](https://github.com/abzu-studio/agent-os/blob/main/SECURITY.md).

By contributing you agree your work is released under the [MIT license](https://github.com/abzu-studio/agent-os/blob/main/LICENSE).
