# Security policy

## Reporting a vulnerability

Report it privately through
[GitHub's private vulnerability reporting](https://github.com/abzu-studio/agent-os/security/advisories/new),
never in a public issue. Include what is affected, how to reproduce it, and its
impact. You'll get a reply within 7 days; fixes ship in the next release, or
sooner for anything serious, with credit to you unless you'd rather not.

## Supported versions

Only the latest weekly release (`vYYYY.MM.DD`) and `main` get fixes. Agent OS
installs from a git checkout and updates with `agent-os update`, which installs
only release tags signed by the release key. How to verify a release yourself,
and how AUR packages, crates and CI actions are pinned:
[docs/supply-chain.md](docs/supply-chain.md).

## Scope

In scope: everything in this repository, including the Rust tools, the
install and boot scripts, and the configs they install. Notably:

- `aospad` serves the companion app on the local network. Each device pairs
  with a code shown on the desktop; the connection is plain HTTP, so only run
  it on networks you trust.
- The `nopasswd` module gives your user sudo without a password, for
  unattended agents. It is off unless your host file turns it on.
- `scripts/secureboot` changes how the machine boots and enrolls Secure Boot
  keys; every step documents its undo.

Bugs in upstream packages (Arch, the AUR, CachyOS, Hyprland) belong upstream.
