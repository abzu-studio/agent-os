# System audit: 2026-12-09

Baseline snapshot taken when this repo started. Nothing listed under
"Problems" has been changed yet; each one needs a decision first.

## Hardware

| Part    | Detail |
|---------|--------|
| CPU     | Intel i7-11700F, 8C/16T, up to 4.9 GHz (no iGPU) |
| GPU     | NVIDIA RTX 3070 (GA104), `nvidia-open` 620.85, `nvidia_drm` modeset=Y, fbdev=Y |
| RAM     | 31 GiB, plus 4 GiB zram swap (zswap disabled on the cmdline) |
| Disk 1  | 477 GB NVMe (WD SN550): 1 GB vfat `/boot`, 476 GB btrfs `/` |
| Disk 2  | 1.8 TB NVMe: btrfs `/home` |
| Display | DP-2 ultrawide, 3440x1440, **currently at 99.98 Hz; supports 165 Hz** |
| Network | Ethernet `enp5s0` in use; Wi-Fi `wlo1` present, down |

## Software

- Kernel 7.3.7-arch1, Limine bootloader, ly on tty1, Hyprland 0.57.2 with
  the **Lua config** (`hyprland.lua`), plus kitty, dolphin, wofi, dunst and Brave.
- 597 packages in total, 40 explicit (see `packages/`). AUR: `brave-origin-bin`, `yay-bin`.
- Boot: firmware 12.2 s + loader 5.4 s + kernel 3.0 s + userspace 3.2 s = **23.8 s**.
  Most of that is firmware and loader time, not Linux.
- Idle memory use is about 2.4 GiB, mostly Brave. Hyprland uses about 330 MB RSS.
- btrfs mount options: `compress=zstd:3,ssd,discard=async`. Good.
- No failed systemd units.

## Problems found (by impact)

### Broken now
1. **No audio session manager.** `pipewire` is installed, but `wireplumber`,
   `pipewire-pulse` and `pipewire-alsa` are not. Audio routing is likely broken,
   and the volume keys call `wpctl`, which ships with wireplumber.
   Fix: `pacman -S wireplumber pipewire-pulse pipewire-alsa`
2. **SUPER+R does nothing.** The launcher is set to `hyprlauncher`, which is not
   installed. Fix: point `menu` at `wofi --show drun` (already installed), or install hyprlauncher.
3. **Media keys do nothing.** `playerctl` and `brightnessctl` are missing.
   brightnessctl is useless on a desktop monitor, so only playerctl matters.
4. **No autostart.** The polkit agent, dunst and nm-applet are installed but
   never started, so GUI privilege prompts (for example dolphin mounting a drive) fail.
5. **Monitor at 100 Hz instead of 165 Hz.** `mode = "preferred"` picks 99.98 Hz.
   Fix: `mode = "3440x1440@165"` on DP-2.

### Should fix
6. **NVIDIA env vars not set.** Recommended for Hyprland on NVIDIA:
   `LIBVA_DRIVER_NAME=nvidia`, `__GLX_VENDOR_LIBRARY_NAME=nvidia`,
   `NVD_BACKEND=direct` (`libva-nvidia-driver` is already installed).
7. **No snapshots possible yet.** `/` is the btrfs top level (subvolid=5) with
   no subvolumes, so snapper or timeshift cannot roll back. Fixing this
   means re-laying out subvolumes, a bigger job to plan separately.
8. **No firewall.** `nftables` is installed but not enabled.
9. **No Rust toolchain.** CLAUDE.md says to write tools in Rust, but cargo is not
   installed. Fix: `pacman -S rustup && rustup default stable`.
10. **Missing fonts.** Only Adwaita and GNU Free fonts are present. Icons in bars or
    launchers need a Nerd Font (for example `ttf-jetbrains-mono-nerd`).
11. `uwsm` is installed, but the session does not appear to run under it.
    Either adopt it (cleaner systemd integration) or remove it.

### Minor
- Firmware boot of 12 s: check the BIOS for Fast Boot and disable unused boot devices.
- Limine loader takes 5.4 s: the timeout can probably be lowered (needs review, since it is a bootloader change).
- ACPI `\TBTS` BIOS errors at boot: harmless firmware noise.
- Brave dumped core once this boot.
- `linux-firmware` pulls in AMD, Radeon, Mediatek and other blobs this
  machine doesn't need. The split packages allow trimming to `-intel`, `-nvidia`, `-realtek` and `-whence`.

## Not yet in the repo
- `/etc/ly/config.ini`, Limine config and kernel cmdline (all need root to read)
- kitty config (the config dir is empty, so defaults are in use)
- Shell config (`~/.bashrc`, `~/.bash_profile`)
