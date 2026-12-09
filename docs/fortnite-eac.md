# Fortnite (Easy Anti-Cheat Linux v2) on claude-os

Status: **applied and verified 2026-12-09.** `eac-status` in the EAC boot reports "All checks passed". Play: `sudo eac-setup boot`.
The game launches (GE-Proton11-14, wow64, D3D12 on the RTX 3070), reaches the lobby and opens the default audio output (PipeWire, currently the HyperX QuadCast S headphone jack). A full match is not yet confirmed: see "Game tuning" below.
This route is unsupported on plain Arch: CachyOS documents
it for CachyOS installs, and Epic has tested CachyOS but not plain Arch. It can
still fail after every step is done right.

## How it works

EAC v2 has no kernel driver. During a session it checks for a locked-down boot:
Secure Boot on, TPM 2.0, a kernel and modules signed by a key Epic recognizes,
lockdown=integrity, BPF LSM, IOMMU on, and kexec disabled.
Arch signs nothing, so the gaming boot uses CachyOS's Epic-recognized kernel
through CachyOS's signed systemd-boot. **Limine stays the default.** You boot
into the EAC kernel once with `BootNext` when you want to play, and every
normal reboot goes back to Limine.

```
power on ─► firmware ─► Limine (default, signed by our own sbctl key) ─► stock Arch kernel
                    └─► BootNext: "CachyOS EAC" ─► CachyOS-signed systemd-boot ─► linux-cachyos-eac
```

Same root filesystem, same Hyprland and same home directory. Only the kernel differs.

## Facts checked on this machine (2026-12-09)

| Item | State |
|---|---|
| Board | ASUS G15CE (prebuilt), BIOS G15CE.313. **Never use `sbctl --firmware-builtin`** (ASUS duplicate keys cause "Secure Boot Violation") |
| TPM | 2.0 present |
| VT-d | On in firmware (ACPI DMAR table present). Kernel IOMMU off because `intel_iommu=on` is not set |
| Secure Boot | Disabled, not in Setup Mode |
| GPU | RTX 3070 → `linux-cachyos-eac-nvidia-open` 7.3.7-3 (in `[cachyos]`), which depends on `nvidia-utils=620.85.02`, the **same version Arch has installed** |
| systemd | 262.2-1. `systemd-boot-cachyos-signed` 262.2_1-1 depends on `systemd=262.2-1` (matches) |
| ESP | `/boot` (vfat, 1 GiB) |
| Limine | 12.11.3, hand-managed. No `/etc/default/limine`, no `limine-update`; `99-limine.hook` only copies the EFI files |

## Decisions

- **Only the `[cachyos]` repo, after `[extra]`, at the lowest priority.** It carries every EAC package,
  so `cachyos-v3` is not needed. pacman takes a package from the first repo that has it, so everything
  else keeps coming from Arch. Don't use `cachyos-repo.sh`: it puts its repos first and swaps in CachyOS's pacman.
- **Don't install `cachyos-settings`.** It pulls in ananicy-cpp, sysctl and udev tweaks.
  Only its `eac-setup` and `eac-status` scripts are needed. Extract those into
  `/usr/local/bin` (or vendor them here).
- **Adopt `limine-mkinitcpio-hook` (AUR).** Under Secure Boot, Limine 12 refuses to boot
  if a kernel's BLAKE2B hash in `limine.conf` is missing or wrong, so every kernel
  update must re-hash, re-enroll and re-sign. This package is the tooling CachyOS uses
  for that, and `eac-setup` drives it directly. It takes over generating
  `limine.conf`, so back up the current one first.
- **The EAC kernel cmdline only goes in the systemd-boot entry.** `module.sig_enforce=1`
  in the Limine entry would block Arch's unsigned NVIDIA module and break the desktop.

## Phases (run one at a time; I can't run sudo)

### 0. Go / no-go gates (change nothing until both pass)
1. **BIOS:** confirm the ASUS G15CE firmware has Secure Boot key management that can clear keys (Setup Mode).
   Prebuilt BIOSes sometimes lack it. If so, this route is dead; stop here.
2. **ESP contents:** run these and review the output:
```
sudo ls -R /boot
sudo cat /boot/EFI/BOOT/limine.conf
```
Firmware today (`efibootmgr -v`): one entry, `Boot0001 "UEFI OS"` → `\EFI\BOOT\BOOTX64.EFI`.
Save a copy as `limine.conf.orig` (`sudo cp <path> /root/limine.conf.orig`) and have a bootable Arch USB at hand.

### 1. Repo and packages (no reboot, reversible) *(adapted)*
```
sudo pacman-key --recv-keys F3B607488DB35A47 --keyserver keyserver.ubuntu.com
sudo pacman-key --lsign-key F3B607488DB35A47
```
Append to `/etc/pacman.conf` **after `[extra]`**:
```
[cachyos]
Server = https://mirror.cachyos.org/repo/x86_64/cachyos
```
```
sudo pacman -Syu sbctl sbsigntools tpm2-tools cachyos-eac-signing-key linux-cachyos-eac linux-cachyos-eac-nvidia-open systemd-boot-cachyos-signed
```
**Do not** install `linux-cachyos-eac-headers`. `cachyos-eac-signing-key` puts the CA in
`/var/lib/sbctl/keys/custom/db/`, which is what `sbctl enroll-keys --custom` reads, and also installs
`/etc/initcpio/post/sbctl`.
Rollback: `pacman -Rns` the packages and delete the repo block.

### 2. Add a tool-managed Limine entry (Secure Boot OFF): `scripts/eac-phase2`
Installs `limine-mkinitcpio-hook` 1.41.0 (prebuilt in `[cachyos]`). Its installer writes
`\EFI\limine\limine_x64.efi` and registers a firmware entry `Limine`, placed **last** (`UEFI_BOOT_ORDER=last`).

**Which config each entry reads** (Limine 12 `CONFIG.md`: the EFI program's own folder first, then
`/boot/limine/`, `/boot/`, `/limine/`, ESP root):
- old `\EFI\BOOT\BOOTX64.EFI` reads `EFI/BOOT/limine.conf`, untouched: one entry, "Arch Linux (linux)"
- new `\EFI\limine\limine_x64.efi` reads `/boot/limine.conf`, generated: an "Arch Linux" folder with
  `linux` and `linux-cachyos-eac`

**The old entry goes stale.** The package overrides mkinitcpio's pacman hook, so later kernel updates write only to
`/boot/<machine-id>/<kernel>/`, not `/boot/vmlinuz-linux`. Do no system updates until the new entry is the default.

Review the generated config, then test once with `sudo efibootmgr --bootnext <Limine number>` and reboot.
A failed boot is recovered by restarting (BootNext is used once). After it works, make it first with
`efibootmgr --bootorder`. Config enrollment is left to phase 5 (`eac-setup` turns it on after keys exist).

Still open before phase 3: `/etc/pacman.d/hooks/99-limine.hook` only refreshes the old unsigned fallback;
retire it once the new entry is the default.

### 3. Enroll keys: `scripts/eac-phase3` (firmware in Setup Mode, Secure Boot off)
In the BIOS only clear the Secure Boot keys; change nothing else and never restore factory keys afterwards.
The script creates our keys, enrolls them with `--microsoft --custom` (never `--firmware-builtin` on ASUS;
the GPU likely needs the Microsoft key), enrolls the config checksum into Limine and signs it.
**Never sign the cachyos-eac files by hand.**

Rescue: a Limine checksum failure stops inside Limine and does **not** fall through. Open the firmware boot
menu and pick "UEFI OS" with Secure Boot off (stale after the next kernel update, so no updates until phase 4
passes). Last resort: Arch USB. After any manual edit of `/boot/limine.conf`, run `sudo limine-enroll-config`.

### 4. Enable Secure Boot
Turn Secure Boot on in the BIOS. Never use "Standard" mode, which restores the factory keys and wipes the CachyOS CA.
Boot normally through Limine and run `sbctl status`.
Rollback, and the universal escape hatch at any step: **turn Secure Boot off in the BIOS.**

### 5. EAC boot entry
`sudo EAC_BOOT_MANAGER=limine eac-setup` *(adapted: the extracted script on plain Arch; read its prompts before accepting, never pass the yes flag)* installs the signed systemd-boot to `\EFI\cachyos-eac\`, adds the
"CachyOS EAC" firmware entry with `--create-only` (boot order unchanged) and writes the
loader entry with `lockdown=integrity lsm=landlock,lockdown,yama,integrity,bpf iommu.passthrough=0
intel_iommu=on module.sig_enforce=1 sysctl.kernel.kexec_load_disabled=1`.
Then `sudo eac-setup boot`, and in the EAC boot run `sudo eac-status`, which must end with `All checks passed`.
Rollback: `efibootmgr -b <num> -B`, then remove `/boot/EFI/cachyos-eac` and `/boot/loader`.

### 6. Launcher and game
Epic Games Launcher Preview for Linux (AppImage, unprivileged), then install Fortnite. It installs EAC v2 itself.

## EAC boot as the default (optional)
`sudo scripts/eac-default on` puts "CachyOS EAC" first in the firmware BootOrder and
Limine second; `sudo scripts/eac-default off` restores Limine first. Only BootOrder
changes (no /boot files, no signing). Trade-offs: every boot runs linux-cachyos-eac
(no unsigned/DKMS modules, no hibernation, kernel updates follow CachyOS).

## Ongoing costs
- `nvidia-utils=620.85.02` is pinned by the EAC module. Arch's NVIDIA updates block
  `pacman -Syu` until CachyOS rebuilds. Wait, don't force it.
- The `systemd=262.2-1` pin works the same way for `systemd-boot-cachyos-signed`.
- A firmware update can drop the "CachyOS EAC" entry. Re-run `eac-setup`.
- The EAC boot cannot use DKMS or out-of-tree modules, hibernation, or kexec.
- Reported issue: NVIDIA Xid 109 hang in Fortnite's "Performance" render mode. Use DirectX 12 instead.

## Game tuning (2026-12-09)

First session in the EAC boot: DX12 lobby was fine, then the game was switched to
Performance mode (`PreferredFeatureLevel=es31`). Loading into a match, the GPU hung:
`NVRM: Xid 109 ... GameThread ... CTX SWITCH TIMEOUT`, and the game died with
"GameThread timed out waiting for RenderThread". That matches the known issue above.

| Change | Where | Undo |
|---|---|---|
| Rendering mode: **Performance** (J's choice); frame cap 160. `scripts/fortnite-tune [performance\|dx12]` | `GameUserSettings.ini` in the Proton prefix | `scripts/fortnite-tune dx12`, or restore a `.bak-*` |
| `VKD3D_DISABLE_EXTENSIONS=VK_NV_raw_access_chains` against the Xid 109 hang (replaced `VKD3D_CONFIG=no_upload_hvv`, which did not help). Reported to make Performance mode stable for several users incl. an RTX 3070 in NVIDIA/open-gpu-kernel-modules#1628 (open, no NVIDIA fix yet); not for everyone | `Exec=` of `dotfiles/applications/epic-games.desktop` | remove it from the `env` |
| VRR for fullscreen apps (`misc.vrr = 2`) | `dotfiles/hypr/hyprland.lua` | set `vrr = 0` |
| NVIDIA shader cache 1 GB → 12 GB (`__GL_SHADER_DISK_CACHE_SIZE`) so vkd3d's pipelines aren't evicted and recompiled (stutter) | same `env` | remove it |

DirectX 11 is gone from Fortnite (v40.10, April 2026), so Performance mode is D3D12 at
feature level ES3_1 through vkd3d-proton, the same path that hung. If it hangs again with
the workaround, fall back to `scripts/fortnite-tune dx12` (DX12 lobby ran fine).

**2026-12-09 13:49: it did hang again.** Performance mode with the workaround in place:
same `Xid 109 ... GameThread ... CTX SWITCH TIMEOUT` about 10 s after loading the
match map (`Vega_Terrain`). Two of two Performance-mode match loads have hung, so
Performance mode is off for now and the game is set to DirectX 12 (not yet tested
in a match). If the next test is on DX12 and the GPU still hangs, the fault is in
vkd3d-proton/driver 620.85.02 generally, not in Performance mode.

**2026-12-09 ~13:58: whole system froze** 3.5 min into a DX12 match (env still
`no_upload_hvv`; the theme thread was reloading dunst/Hyprland during the match).
No Xid or other kernel message was saved. Afterwards the PC would not POST until J
pulled one RAM stick (now 16 GB). No MCE/EDAC/bad-page errors in any boot. Unresolved:
GPU hang vs memory. Next: reseat the stick, run `memtester` (userspace, no boot
change), check XMP, then test `VK_NV_raw_access_chains` off in Performance mode.

Not added on purpose: lib32 packages (Proton runs wow64), gamemode/MangoHud,
NVIDIA/GBM session variables (the game already renders on the 3070 without them).

Expect stutter in the first matches while shaders compile; it fades as the cache fills.

Logs to read after a session:
- game: `~/.local/share/com.epicgames.eglv2/compat/compatdata/Fortnite/pfx/drive_c/users/steamuser/AppData/Local/FortniteGame/Saved/Logs/FortniteGame.log`
- launcher: `~/.local/share/com.epicgames.eglv2/logs/`
- GPU faults: `journalctl -b -1 -k | grep -i xid` (previous boot = the EAC boot)

Verified 2026-12-09: the launcher's environment reaches Proton (the launcher appends
`no_descriptor_heap` to `VKD3D_CONFIG` itself). Fully quit the launcher (it minimizes
to the tray) and reopen it from the app menu for an `Exec=` change to apply.

## Sources
- CachyOS wiki, Easy Anti-Cheat: https://wiki.cachyos.org/configuration/easy_anti_cheat/
- CachyOS wiki, Secure Boot: https://wiki.cachyos.org/configuration/secure_boot_setup
- CachyOS November 2026 release: https://cachyos.org/blog/2611-november-release
- GamingOnLinux, Fortnite Linux beta: https://www.gamingonlinux.com/2026/12/fortnite-arrives-on-linux-in-beta-but-not-for-steamos-yet/
- NVIDIA open-gpu-kernel-modules #1628 (Fortnite Xid 109): https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1628
- Omarchy security manual: https://omarchy.org/manual/security/
- `eac-setup` source read from cachyos-settings 1:1.4.9-1
