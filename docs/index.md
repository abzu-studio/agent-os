# Agent OS documentation

Agent OS is an Arch-based Linux distribution built around AI agents and
obsessively optimized. One command turns a clean Arch install into a fast,
minimal Hyprland desktop where your agent (Claude Code by default; Codex,
Gemini CLI or your own) is part of the system: you talk to it, hand it a
screenshot, approve what it does from a notification, and run it from the
command palette. Nothing runs until it is needed, and every update can be
undone from the boot menu.

![The Agent OS desktop: the command palette over the task manager, with live cards for a song, two agent sessions and notifications](media/desktop.png)

## Start here

| | |
|---|---|
| [Install](install.md) | What you need, the Arch install it goes on, and the one command |
| [First steps](first-steps.md) | Your first ten minutes: sign in to your agent, Wi-Fi, theme, the companion app |
| [Keybindings](keybindings.md) | Every shortcut, by what it does |

## Using Agent OS

| | |
|---|---|
| [Modules](modules.md) | Every optional feature and how to turn it on or off |
| [Agents](agents.md) | Pick your AI agent, add your own, voice, live session cards, the sandbox |
| [Companion app](companion.md) | Every desktop module on a tablet or laptop, paired by a code |
| [Updates](updates.md) | One command, a snapshot first, and rollback if the desktop doesn't start |
| [Snapshots and boot rollback](snapshots.md) | Step back to before any update from the boot menu |
| [Troubleshooting](troubleshooting.md) | When something is wrong: what to check and how to get back |

## How Agent OS works

- **Layers.** Everything the repository installs belongs to one layer: the
  **base** every install gets, **hardware** layers detected from your machine,
  opt-in **modules**, and an optional **host** file with one machine's choices.
  See [Architecture](architecture.md).
- **The repository is the system.** Configs live in the repository you cloned
  and are linked into place. `install.sh` is idempotent: re-run it at any time
  and the machine matches the repository again. `agent-os drift` shows any
  difference.
- **No idle services.** What must run starts on demand and exits when idle.
  CI holds every change to [performance budgets](performance.md) measured on
  a freshly installed desktop.
- **Signed releases.** A release every Monday, tagged and signed; updates
  install only signed releases ([supply chain](supply-chain.md)).

The [live roadmap](https://abzu-studio.github.io/agent-os/roadmap/) shows
every area of the OS and where its work stands. To help build it, read
[Contributing](CONTRIBUTING.md).
