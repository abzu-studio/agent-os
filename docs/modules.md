# Modules

Everything optional in Agent OS is a module: an AI agent, gaming, updates,
backups. A module brings its packages, configs, services, desktop tools,
keybinds and its companion app tab, and takes them all away again when you
turn it off. Nothing of a module that is off is installed or runs.

With no choices made, an install has one module: `claude`.

## Turn modules on or off

### In Dial

**Super+I**, Modules lists every module with one line on what it adds, and
above them the hardware layers detected on this machine. Switch modules on or
off, then **Install now**: `install.sh` runs in a terminal and applies the
change. Dial says when a change is still waiting for it. The companion
app's Dial tab has the same list.

### In a host file

Your machine's choices live in `hosts/<name>/host.conf` in your clone of the
repository. Dial makes one named after the machine the first time you
save a choice; you can also write it yourself:

```sh
# hosts/my-pc/host.conf
MODULES=(claude updates power backup gaming)
```

```sh
AOS_HOST=my-pc ~/agent-os/install.sh   # the first time; remembered after that
~/agent-os/install.sh                  # after any later edit
```

A host file can also hold monitor overrides in `hosts/<name>/hypr.lua`
(Dial, Display writes them for you). Keep a host to that machine's own
choices; see [`hosts/workstation`](https://github.com/abzu-studio/agent-os/tree/main/hosts/workstation)
for an example.

### What turning one off does

`install.sh` stops the module's services, removes the configs and links it put
in place (unless you changed them), uninstalls its desktop tools, and drops
its keybinds. Its packages stay installed, because pacman can't know whether
you also use them: `agent-os drift` lists them with a `+`, and
`sudo pacman -Rns <package>` removes the ones you don't want. Your own data
(an agent's sign-in, backups, music library) is never deleted.

## Every module

### Agents

| Module | Adds |
|---|---|
| `claude` | Claude Code (installed and kept current with its native installer) and the Claude desktop app, their sessions as live cards with Allow and Deny, and voice control (**Super+Space**). On by default |
| `codex` | OpenAI Codex CLI, its sessions as live cards with Allow and Deny |
| `gemini` | Google Gemini CLI, its sessions as live cards |
| `sandbox` | Claude Code runs every command in a sandbox: writes stay in the project, secrets are unreadable, network only to known hosts ([guide](sandbox.md)) |
| `nopasswd` | `sudo` without a password, for agents that run unattended. Off by default: anything running as you can then act as root |

Turn on as many agents as you like; Dial, Agent picks the one the desktop
uses. See [Agents](agents.md).

### System

| Module | Adds |
|---|---|
| `updates` | One-command updates (`agent-os update`, Dial, the companion app) with a snapshot first, a changelog, a daily check and a bar indicator; rolls itself back if the desktop stops starting ([guide](updates.md)) |
| `backup` | Encrypted daily [restic](https://restic.net) backups of your home folder, Secure Boot keys and saved networks, to a drive, a server or the cloud. Set up and run from Dial; `agent-os backup restore` after a reinstall |
| `power` | Power profiles (saver, balanced, performance) and sleep when idle, from Dial, the bar or the companion app, with no daemon ([guide](power.md)) |

### Apps and devices

| Module | Adds |
|---|---|
| `gaming` | Steam with the 32-bit driver for your GPU, low-latency game rules (tearing, direct scanout, flat mouse), NTSYNC, a performance profile while a game runs, the Epic Games Launcher, and an optional anti-cheat boot ([guide](gaming.md)) |
| `post` | Post: mail, agent first: **Super+O**, a brief of your inbox, one thread at a time, drafted replies you hold to send, companion tab |
| `slate` | Slate: a desktop on every empty workspace: the Desktop folder's files, folders and app shortcuts on a grid you arrange by dragging, double-click to open, right-click for more; drag files out to any app or drop them in from one; free workspaces where windows float (**Super+Shift+V**), **Super+D** for an empty one; companion tab ([guide](https://github.com/abzu-studio/agent-os/blob/main/tools/crates/slate/README.md)) |
| `trellis` | Trellis: your files and the network's shares as a graph: **Super+G**, folders open as you click, a graph-view settings panel (filters, groups, display, forces), shares on the network found by mDNS or saved (SMB, SFTP, WebDAV, FTP, passwords in the keyring), companion tab |
| `tune` | YouTube Music without a browser: **Super+Y**, live card, companion tab |
| `toss` | Toss: AirDrop with iPhones, iPads and Macs nearby, both ways. Needs a [supported Wi-Fi card](https://github.com/t4t5/owly#supported-hardware) ([guide](https://github.com/abzu-studio/agent-os/blob/main/tools/crates/toss/README.md)) |
| `1password` | The 1Password app, CLI and SSH agent for ssh and git ([guide](1password.md)) |
| `downloads` | [qBittorrent](https://www.qbittorrent.org) for torrent downloads: a desktop app with no background service, started from the launcher |

## Hardware layers

Drivers are not modules: `scripts/hardware` detects the GPU, CPU and whether
the machine is a laptop, and `install.sh` adds the matching layers (the right
NVIDIA driver for the card's generation, AMD or Intel graphics, hybrid
laptops, microcode, battery and lid). Dial, Modules shows what was found.
See [Hardware](hardware.md).

## Companion app tabs

Each tab of the [companion app](companion.md) is a small module of its own,
on or off in `~/.config/deck/config`. A tab whose desktop module is off
(music, AirDrop, voice) doesn't show.
