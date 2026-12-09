# Fortnite (Easy Anti-Cheat Linux v2) on agent-os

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

## Facts checked before setup (2026-12-09)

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
  `/usr/local/bin`.
- **Adopt `limine-mkinitcpio-hook` (in `[cachyos]`).** Under Secure Boot, Limine 12 refuses to boot
  if a kernel's BLAKE2B hash in `limine.conf` is missing or wrong, so every kernel
  update must re-hash, re-enroll and re-sign. This package is the tooling CachyOS uses
  for that, and `eac-setup` drives it directly. It takes over generating
  `limine.conf`, so back up the current one first.
- **The EAC kernel cmdline only goes in the systemd-boot entry.** `module.sig_enforce=1`
  in the Limine entry would block Arch's unsigned NVIDIA module and break the desktop.

## Setup: `scripts/secureboot`

One resumable script, run after `./install.sh` from a normal (non-EAC) boot. Each run reads
the firmware state and does the next step, asking first, or prints the BIOS/reboot step to
do. The undo for every step is at the top of the script. Universal escape hatch: Secure Boot
OFF in the BIOS.

1. **Limine under limine-mkinitcpio-hook, EAC kernel installed.** Writes `/etc/kernel/cmdline`
   from `/proc/cmdline` and `/etc/default/limine`, then installs `packages/secureboot.txt`.
   The hook adds a firmware entry "Limine" at the end of the boot order.
2. **Test boot, then make Limine the default.** `sudo efibootmgr --bootnext <Limine>`, reboot,
   re-run: it moves Limine first and preselects the stock kernel.
3. **Keys** (firmware in Setup Mode: clear the keys in the BIOS, change nothing else).
   `sbctl enroll-keys --microsoft --custom`, then Limine's config checksum is enrolled and signed.
   Never `--firmware-builtin` (ASUS duplicate keys), never sign the cachyos-eac files by hand.
4. **Secure Boot on** in the BIOS. Never "Standard" mode: it restores factory keys and wipes the CachyOS CA.
5. **EAC entry.** `eac-setup`/`eac-status` are extracted from `cachyos-settings` into
   `/usr/local/bin` (the package itself stays off) and `eac-setup` adds "CachyOS EAC" with
   `lockdown=integrity lsm=landlock,lockdown,yama,integrity,bpf iommu.passthrough=0
   intel_iommu=on module.sig_enforce=1 sysctl.kernel.kexec_load_disabled=1`. Boot order unchanged.

Rescue: a Limine checksum failure stops inside Limine. Turn Secure Boot off, or boot an Arch
USB. After any manual edit of `/boot/limine.conf`, run `sudo limine-enroll-config`.

Then install the Epic Games Launcher AppImage to `~/Applications` (see `install.sh`) and
Fortnite; the game installs EAC v2 (`/usr/local/bin/easyanticheat_eos`) itself.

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
| Input lag: Hyprland `allow_tearing = true` plus a `fortnite-low-latency` rule (`immediate`, `content = "game"`) and `render.direct_scanout = 2`, so frames skip the compositor's vsync wait. Frame cap left at J's 240 (tearing above 165 Hz, VRR below); Reflex On+Boost in game (works through GE-Proton's dxvk-nvapi). `fortnite-tune` also sets `bDisableMouseAcceleration=True` | `dotfiles/hypr/hyprland.lua`, `GameUserSettings.ini` | `allow_tearing = false`, delete the rule |
| System-wide mouse acceleration off (`input.accel_profile = "flat"`). Mouse: Logitech PRO X 2 receiver at 480 Mbit/s, `bInterval` 1 = 8000 Hz; `usbhid.mousepoll` does not apply to high-speed devices | `dotfiles/hypr/hyprland.lua` | remove the line |
| NTSYNC: `ntsync` module loaded at boot, `/dev/ntsync` mode 0666 so GE-Proton uses it (`WINENTSYNC`) instead of fsync | `dotfiles/etc/modules-load.d/ntsync.conf`, `dotfiles/etc/udev/rules.d/60-ntsync.rules` | delete both from /etc and the manifest |
| CPU energy preference `performance` (was `balance_performance`) via tmpfiles; no daemon, so no gamemode | `dotfiles/etc/tmpfiles.d/cpu-epp.conf` | delete it, reboot |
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

Not added on purpose: lib32 packages (Proton runs wow64), gamemode (its CPU boost is done by `cpu-epp.conf` without a daemon), MangoHud, NVIDIA PowerMizer (`nvidia-settings` needs X11; the GPU boosts under load and Reflex Boost holds clocks),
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
