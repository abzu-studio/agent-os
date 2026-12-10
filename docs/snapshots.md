# Snapshots and boot rollback

`scripts/snapshots` makes a bad update something you step back from instead of
repair. It takes a btrfs snapshot of the system before every pacman
transaction and every `install.sh` run, and lists each one in the Limine boot
menu. If an update breaks the machine, restart, open **Snapshots** in the boot
menu and pick the one from before it.

```sh
scripts/snapshots      # once, after install.sh; safe to re-run
```

It needs `/` on btrfs (archinstall's btrfs layout, or a plain btrfs root) and
Limine. `/home` is not part of system snapshots, so rolling back never touches
your files.

## How it works

| Piece | What it does | Cost |
|---|---|---|
| [snapper](https://github.com/openSUSE/snapper) | Takes and numbers the snapshots of `/` (config `root`, subvolume `/.snapshots`) | Nothing resident: `snapperd` starts on a D-Bus call and exits when idle. No timeline timers |
| [snap-pac](https://github.com/wesbarnett/snap-pac) | A `pre` snapshot before every pacman transaction and a `post` one after, described by the command and the packages | One btrfs snapshot each: instant, and it shares every unchanged block |
| [limine-snapper-sync](https://gitlab.com/Zesko/limine-snapper-sync) | Its snapper plugin adds each `pre` and manual snapshot to the Limine menu when it is taken, and removes it when the snapshot goes | Runs per snapshot; its watcher service is left off |
| `btrfs-overlayfs` initramfs hook | Boots a read-only snapshot with a RAM overlay, so the system runs normally from it | A few KB of initramfs |
| `zzz-agent-os-snapshots.hook` | After each transaction, keeps the newest 10 numbered snapshots (5 marked important) | Runs per transaction |

limine-snapper-sync's own login notifiers (XDG autostart) are not started:
Agent OS runs only `limine-snapper-restore --notify` at login, which offers to
keep a snapshot you booted and exits at once otherwise. Its resident
journal-watching notifier stays off.

`install.sh` takes its own snapshot ("install.sh ...") before it changes
anything. The companion app's **Snapshots** tab lists them and can take one on
demand. Snapshot entries copy the kernel and initramfs they need to `/boot`;
limine-snapper-sync keeps one copy of each kernel version and drops the oldest
entries before `/boot` passes 85% full. After the first, snapshots between kernel updates cost
`/boot` nothing; each new kernel version costs one kernel and initramfs (more
with NVIDIA). With the anti-cheat boot, its kernel is left out of snapshot
entries, as it never boots from this menu.

## Going back

1. Restart and open **Snapshots** in the Limine menu; pick the snapshot from
   before the change. The system boots from it, read-only on disk, writable in
   RAM: try it.
   If the anti-cheat boot is your default (`scripts/eac-default on`), the
   machine skips the Limine menu: pick **Limine** in the firmware's boot menu
   while it starts.
2. To keep it, run `sudo limine-snapper-restore` from that boot and restart.
   Without that, the next normal boot is the current system again.

On a root that is not a subvolume (`/` mounted from btrfs's top level), the
restore copies files back with rsync, which is slower than switching
subvolumes but needs no layout change.

## Secure Boot

With `ENABLE_ENROLL_LIMINE_CONFIG=yes` (set by `scripts/secureboot`), Limine
only boots a `limine.conf` whose checksum is built into it. Every snapshot
changes the menu, so limine-entry-tool re-enrolls the checksum and re-signs
Limine with sbctl each time. `scripts/snapshots` checks both before it
finishes; if a check fails, do not reboot, and run `sudo limine-enroll-config`.

## Undo

```sh
sudo snapper -c root delete-config        # deletes every snapshot and /.snapshots
sudo pacman -Rns snap-pac limine-snapper-sync snapper
sudo rm /etc/mkinitcpio.conf.d/agent-os-snapshots.conf /etc/pacman.d/hooks/zzz-agent-os-snapshots.hook
sudo sed -i '/^EXCLUDE_SNAPSHOT_\(TYPES\|ENTRIES\)=/d; /^RESTORE_METHOD=/d' /etc/default/limine
sudo limine-update
```

If Limine wasn't run by limine-entry-tool before, `scripts/snapshots` installed
`limine-mkinitcpio-hook`, which now writes `limine.conf`; your earlier one is
in `/root/limine.conf.orig`.
