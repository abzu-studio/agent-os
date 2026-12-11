# Installer

The Agent OS installer image takes a blank PC to the full desktop. Write it to
a USB stick, boot it, answer a few screens, and it installs Arch Linux with
Agent OS on top: the same result as `install.sh` on an existing Arch install,
with the disk, boot loader and snapshots set up for you.

## Get it

Every weekly [release](https://github.com/abzu-studio/agent-os/releases) has
`agent-os-YYYY.MM.DD-x86_64.iso` with `SHA256SUMS-iso`, signed by the release
key (`SHA256SUMS-iso.sig`, see [supply chain](supply-chain.md)). Check both, then
write it to a USB stick of 2 GB or more (everything on the stick is erased):

```sh
curl -sLO https://raw.githubusercontent.com/abzu-studio/agent-os/main/.github/release-signers
ssh-keygen -Y verify -f release-signers -I release@agent-os -n file -s SHA256SUMS-iso.sig < SHA256SUMS-iso
sha256sum -c SHA256SUMS-iso
sudo dd if=agent-os-*.iso of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress
```

Any image writer works too (GNOME Disks, Fedora Media Writer, Ventoy, Rufus in
DD mode).

## Boot it

Pick the USB stick in the firmware's boot menu. Secure Boot must be off while
installing: the image is not signed. Afterwards, `scripts/secureboot` (module
`gaming`) can turn it back on with your own keys. If the screen stays black,
pick **Agent OS installer (safe graphics)** in the boot menu.

The image boots on UEFI and BIOS. UEFI is recommended: snapshots and boot
rollback need it.

## The installer

A full-screen app (`aosinstall`, in Rust, rendered on the CPU like every
Agent OS panel) walks through:

| Screen | What you choose |
|---|---|
| Welcome | Nothing yet: it shows the processor, graphics, memory and firmware it found, and the drivers that will be installed for them (the same detection `install.sh` uses) |
| Network | A Wi-Fi network, unless a cable already works. Networks you join are kept for the installed system |
| Language, keyboard and time | Searchable lists; the keyboard tab has a field to try the layout |
| Disk | The disk to erase. Disks under 30 GB and the installer's own stick are not offered |
| Account | User name, computer name, password (stored only as a SHA-512 hash) |
| Modules | The optional modules from `dotfiles/modules.txt`, and snapshots |
| Review | Everything at once; hold the button to erase the disk and install |

The install takes 15 to 40 minutes, mostly compiling the desktop tools for
your exact CPU. **Show details** shows the log as it goes. When it is done,
remove the stick and restart; the log is kept in
`/var/log/agent-os-install.log`.

**Open a terminal instead** (on the first screen) leaves a root shell for
repairs; `agent-os-installer` starts the installer again.

## What it does

`scripts/install-os` does the work; the app only collects the answers.

1. **Disk.** GPT: a 1 MiB BIOS boot partition, a 2 GiB EFI system partition
   mounted at `/boot` (kernels, and the kernels of snapshot boot entries), and
   btrfs for the rest with subvolumes `@` (`/`), `@home`, `@log` (`/var/log`)
   and `@pkg` (`/var/cache/pacman/pkg`). Home, logs and the package cache stay
   out of system snapshots, so a rollback never touches your files.
   Mounted `noatime,compress=zstd:1`.
2. **Base.** `pacstrap` of the distro's Arch packages (`packages/pacman.txt`)
   and the CPU's microcode; time zone, locale, keyboard, host name, and your
   user in `wheel`. root has no password.
3. **Agent OS.** The repo is cloned to `~/agent-os` (from the copy in the
   image, which is the version it installs; `origin` points at GitHub for
   updates) with a host `hosts/<computer name>/` holding your modules and, if
   not US, your keyboard. Then `install.sh` runs as you, in a container of
   the new system on this machine, exactly as on any Arch install: hardware
   layers, `[cachyos]`, the AUR, tools, units.
4. **Boot.** Limine, managed by limine-entry-tool from `/etc/kernel/cmdline`,
   first in the UEFI boot order and also at the fallback path
   `EFI/BOOT/BOOTX64.EFI` (so a firmware that forgets its entries still
   boots it). On BIOS, Limine's BIOS stage in the boot partition.
5. **Snapshots** (UEFI, if chosen): `scripts/snapshots`, as on any install.

Only the chosen disk is written. Another disk with Windows or another system
is left as it is; pick it in the firmware's boot menu.

## Unattended install

For many machines, or a test, the installer runs without questions: put a
file `install.conf` on any small volume labelled `AOS-AUTO` (a second USB
stick, or a partition) and boot the image with it attached.

```ini
disk=auto            # or /dev/nvme0n1; auto = the only fixed disk of 30 GB or more
user=ada
password=$6$...      # from: openssl passwd -6   (plain text works too)
hostname=atlas
timezone=Europe/Berlin
locale=de_DE.UTF-8
keyboard=de          # an XKB layout, optionally with a variant: fr(azerty)
modules=gaming music # from dotfiles/modules.txt
snapshots=yes
after=reboot         # reboot (default), poweroff or shell
```

Progress and errors go to the screen and to `install.out` on the same volume,
and the full log to `install.log`.

## Build and test it yourself

On Arch, with `archiso`, `rust` and `git`:

```sh
scripts/iso out/                    # out/agent-os-YYYY.MM.DD-x86_64.iso, from HEAD
scripts/isotest out/*.iso uefi      # or bios: a VM installs it on a blank disk,
                                    # boots it, logs in and checks the desktop
aosinstall --preview disk disk.ppm  # any screen, rendered without a display
```

The profile is `iso/`: about 30 packages (kernel and firmware, disk tools,
NetworkManager, cage, JetBrains Mono), no daemons beyond NetworkManager and
timesyncd. CI builds the image and runs `scripts/isotest` on UEFI and BIOS for
every pull request that changes what an install is made of, and the weekly
release attaches the tested image.
