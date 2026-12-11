# Updates

Module `updates` updates the packages and Agent OS together with one command,
behind a safety net, and puts the earlier versions back by itself if the
desktop stops starting.

```sh
agent-os update            # snapshot, update everything, show what changed
agent-os update check      # just list what an update would change
agent-os update rollback   # put back the versions from before the last update
```

Settings (**Super+I**, Updates) and the companion app's Settings tab show what
is waiting, with Agent OS's changes and every package's old and new version,
and run the same commands. The top bar shows an arrow while an update is
ready (with a dot), once a restart is due (accent) or when the last one failed
or was rolled back (yellow).

Turn it on in Settings (Modules) or in your host file, then run `install.sh`:

```sh
MODULES=(updates)
```

Without the module, update by hand: pull the repository and run the installer,
which updates the packages too. Take a snapshot first if you have
[snapshots](snapshots.md) set up (`sudo snapper -c root create -d "before update"`).

```sh
git -C ~/agent-os pull && ~/agent-os/install.sh
```

## What an update does

1. Checks first: AC power on a laptop, 2 GB free, no other pacman running, and
   your checkout able to move forward cleanly. Nothing has changed if any fails.
2. Records the installed package versions and Agent OS's commit. A newer
   release must carry a tag signed by the release key
   ([supply chain](supply-chain.md)), or nothing is installed.
3. Takes a snapshot "agent-os update" (with [snapshots](snapshots.md) on),
   bootable from the boot menu under *Snapshots*.
4. Moves Agent OS to its newest weekly release (tags `vYYYY.MM.DD`). A
   checkout already past it, such as `main`, stays where it is.
5. Runs the new `install.sh` (pacman `-Syu`, the release's AUR pins, configs,
   tools, units); AUR builds stay in pacman's cache for a rollback. pacman is never forced: if it refuses (a version pin,
   a conflict), the update stops before anything changes.
6. Reads pacman's log for a package hook that failed (an initramfs, a boot
   entry). If one did, it says so and stops short of asking for a restart:
   `/boot` may be behind the system, so fix it first.
7. Otherwise asks for a restart when the kernel, a driver, the firmware or a
   core library changed.

## Rollback

After an update, the next boots are watched until the desktop starts.
Hyprland reports each start (`update booted`); at boot,
`agent-os-update-boot.service` counts boots that never got there. On the third
start without a desktop, before the login screen, it reinstalls the earlier
package versions from pacman's cache, moves Agent OS back to its earlier
commit and restarts. Settings says it happened.

Reinstalling packages, rather than copying files back, runs every package's
hooks again, so the initramfs and the kernels on `/boot` match the system.
If an earlier version is missing from the cache (say, after `paccache -r`),
nothing is changed: boot the "agent-os update" snapshot instead, and keep it
with `sudo limine-snapper-restore`.

`agent-os update rollback` does the same by hand at any time until the next
update, and also reinstalls the configs and tools of the earlier version.

A kernel that can't boot at all never reaches the counter: pick the snapshot
in the boot menu.

## /boot during updates

`/boot` is mounted on first use, not at boot. Kernel and boot loader hooks
refuse a `/boot` on an automount point, so two pacman hooks (base, not this
module) mount it plainly for the length of every transaction and put the
automount back after the last hook. If pacman stops mid-transaction, `/boot`
stays plainly mounted until the next transaction or restart, which is harmless.

## Cost

| Piece | Runs | Cost |
|---|---|---|
| `agent-os-update.timer` | 10 minutes after login, then daily; skipped during a game | A `git fetch` and `checkupdates` (a copy of the package databases), at idle priority |
| `agent-os-update-boot.service` | At boot, only while an update is unconfirmed | Skipped by its condition otherwise: nothing starts |
| `update booted` | Once per login (Hyprland) | One small script |

The boot check runs from a root-owned copy, `/usr/local/lib/agent-os/update`,
and reads your files only as data. State is in `~/.config/agent-os/update.*`
and `/var/lib/agent-os/`.

## Undo

Remove `updates` from your host's modules and run `install.sh`; it removes the
timer, the boot check and the root-owned copy. `/var/lib/agent-os/` keeps the
last rollback point until you delete it.
