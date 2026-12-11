# Install

Agent OS installs on top of a fresh Arch Linux. You install Arch with its own
guided installer, then one script adds everything else: packages, drivers for
the hardware it finds, configs, the desktop tools and your AI agent.

## From the installer image

The quickest way onto a blank machine: boot the Agent OS image and its
graphical installer does all of this page for you, Arch included. See
[Installer](installer.md). The rest of this page is for adding Agent OS to an
Arch you already have.

## What you need

- An x86-64 PC with UEFI firmware (snapshots and boot rollback need it).
- 30 GB of disk or more, and an internet connection for the install.
- Any GPU: NVIDIA, AMD and Intel are detected, hybrid laptops included
  ([hardware](hardware.md)).
- Secure Boot off while installing Arch. The `gaming` module can turn it back
  on later with your own keys ([gaming](gaming.md)).

## 1. Install Arch

Boot the [Arch Linux ISO](https://archlinux.org/download/) and run
`archinstall`. These choices matter; leave the rest at their defaults:

| Setting | Choose | Why |
|---|---|---|
| Disk layout | Erase the disk, **btrfs**, with the default subvolumes | Snapshots and boot rollback |
| Bootloader | **Limine** | The boot menu that lists snapshots |
| Swap | **zram** | Swap in compressed memory, no swap partition |
| Profile | Minimal | Agent OS brings the desktop and the login screen |
| Network | **NetworkManager** | Settings and the top bar drive it |
| User | Your user, as a **superuser** (in `wheel`) | `install.sh` runs as you and uses `sudo` |
| Time zone, locale, keyboard | Yours | Agent OS never sets them |

Finish, reboot into the new system and log in as your user on the console.

## 2. Install Agent OS

```sh
sudo pacman -S --needed git
git clone https://github.com/abzu-studio/agent-os ~/agent-os   # any path works
~/agent-os/install.sh
~/agent-os/scripts/snapshots   # recommended: snapshots and boot rollback
reboot
```

`install.sh` takes 15 to 40 minutes, mostly building the desktop tools for your
exact CPU. It asks for your password for `sudo`, prints one line per step, and
ends with any warnings. It runs four steps, each also runnable alone:

| Step | Does |
|---|---|
| `packages` | The base packages, the driver and microcode for your hardware, each module's packages, and pinned AUR packages built from reviewed commits |
| `links` | Links every config into place from the repository, and removes what a module that is now off put there |
| `tools` | Builds and installs the desktop tools (Rust, release builds) into `~/.local/bin`, and your agent |
| `units` | Puts every system and user service in the state the repository gives it |

`install.sh` never touches the bootloader. The two scripts that do are
separate and optional: `scripts/snapshots` (snapshots in the boot menu, see
[Snapshots](snapshots.md)) and `scripts/secureboot` (Secure Boot and the
anti-cheat kernel, module `gaming`, see [Gaming](gaming.md)).

The clone is the system: keep it. `~/.config/agent-os/repo` points at it, so it
can live anywhere, but moving it means running `install.sh` again from the new
place.

## 3. Pick your modules (optional)

With no further choices you get the distro defaults: the base desktop and
Claude Code (module `claude`). Optional features such as gaming, updates,
backups or power profiles are modules. Turn them on in Settings after the first
login (**Super+I**, Modules), or before installing, in a host file:

```sh
mkdir -p ~/agent-os/hosts/my-pc
echo 'MODULES=(claude updates power backup)' > ~/agent-os/hosts/my-pc/host.conf
AOS_HOST=my-pc ~/agent-os/install.sh       # the host is remembered for later runs
```

See [Modules](modules.md) for every module and what it adds.

## 4. Check the result

After the reboot, the ly login screen appears. Log in, and the desktop starts.
In a terminal (**Super+Q**):

```sh
agent-os check     # prints only problems; no output means the machine matches the repo
```

Then go through [First steps](first-steps.md).

## Re-running and repairing

`install.sh` is idempotent. Run it again at any time: after editing a host
file, after pulling a newer version, or when `agent-os check` reports
something out of place. It changes only what differs.

## Removing Agent OS

Agent OS is a layer on Arch, not a fork, so there is no uninstaller that
leaves a "plain Arch" behind. To go back, reinstall Arch, or boot a snapshot
from before the install with [snapshots](snapshots.md) set up first. Your home
folder is never part of system snapshots.
