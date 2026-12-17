# Gaming

The `gaming` module installs Steam ready to play and tunes Agent OS for the lowest
input lag and steady frame times, and `scripts/secureboot` adds an optional boot for games protected by
Easy Anti-Cheat (EAC) v2's kernel checks. Turn the module on in your host file:

```sh
MODULES=(gaming)
```

## What the module installs

| Feature | Where | Undo |
|---|---|---|
| Steam, from Arch's `[multilib]` (turned on by `install.sh`), with the 32-bit OpenGL and Vulkan driver for the detected GPU: `lib32-nvidia-utils`, `lib32-nvidia-580xx-utils`, `lib32-vulkan-radeon`, `lib32-vulkan-intel` or `lib32-vulkan-nouveau` (both on a hybrid laptop, software Vulkan in a VM), installed in the same step so pacman never picks a stray driver for Steam. Plus `ttf-liberation`, the Arial-compatible fonts many games expect | `packages/gaming.txt`, `packages/gaming+<gpu layer>.txt` | drop the module, then `sudo pacman -Rns steam` |
| Steam sharp at any display scale: Hyprland draws XWayland apps 1:1 and Steam scales its own interface to the focused screen (`STEAM_FORCE_DESKTOPUI_SCALING`). Every way in (launcher, palette, a game's shortcut, a `steam://` link, the companion app) goes through the same launcher | `scripts/steam` (linked to `~/.local/bin/steam`), `dotfiles/applications/steam.desktop` | drop the module |
| Steam's library tiles like any app; its friends list, settings and dialogs float. Session restore leaves Steam and its games out | `dotfiles/hypr/gaming.lua`, `dotfiles/hypr/hyprland.lua` | drop the module |
| Native Linux games Steam starts (Steam gives each one `SteamGameId`) get the same low-latency rule and auto game mode as Proton games | `dotfiles/hypr/gaming.lua` | drop the module |
| Companion app **Games** tab: your Steam games, last played first; tap one to play it on the desktop, or open Steam or Big Picture | `tools/crates/deck` (`games`) | `games = off` in `~/.config/deck/config` |
| Windows games (Proton/Wine) tear instead of waiting for vsync and are scanned out directly (`game-low-latency` rule, `content = "game"`); VRR for fullscreen apps | `dotfiles/hypr/gaming.lua`, `dotfiles/hypr/hyprland.lua` | drop the module |
| No mouse acceleration (`accel_profile = "flat"`) | `dotfiles/hypr/gaming.lua` | drop the module |
| NTSYNC: `ntsync` loaded at boot and `/dev/ntsync` usable, so Proton uses it instead of fsync | `etc/modules-load.d/ntsync.conf`, `etc/udev/rules.d/60-ntsync.rules` | delete both from `/etc` |
| Auto game mode: when a game window is fullscreen, the power profile goes to `performance` (ACPI platform profile and CPU energy preference, through `scripts/power`) and the user's `background.slice` is frozen; all of it goes back when the game exits, to the profile chosen in Dial (module `power`) or `balanced`. The companion app's desktop tab shows it. No daemon: Hyprland starts `scripts/gamemode` for the game, and it exits with it | `scripts/gamemode`, `dotfiles/hypr/gaming.lua` | drop the module |
| Epic Games Launcher entry (the AppImage is downloaded by you to `~/Applications`) | `dotfiles/applications/epic-games.desktop` | drop the module |

On NVIDIA (detected, any module), `dotfiles/hypr/gpu-nvidia.lua` raises the
shader cache to 12 GB so vkd3d-proton pipelines are not evicted and recompiled
(stutter), and sets `VKD3D_DISABLE_EXTENSIONS=VK_NV_raw_access_chains`, a
workaround for the Xid 109 GPU hang some D3D12 games hit
([NVIDIA/open-gpu-kernel-modules#1628](https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1628)).

Steam starts only when you open it, and nothing of it runs at login. Proton comes
from Steam itself (Settings > Compatibility); a custom build such as GE-Proton goes in
`~/.local/share/Steam/compatibilitytools.d`. On a hybrid laptop, set a game's launch
options to `prime-run %command%` to play it on the NVIDIA GPU.

Left out on purpose: Feral's gamemode
(auto game mode does its work without a daemon), MangoHud, and NVIDIA PowerMizer
(`nvidia-settings` needs X11; the GPU boosts under load). Expect some stutter in
a game's first sessions while its shader cache fills.

While a Windows game runs, Agent OS holds back: `scripts/check` exits at once,
`install.sh` does not restart the audio engine, and the day/night theme switch
waits for the game to exit.

## Couch gaming

The `couch` module turns a TV (or any second screen) into a game console you play
from the sofa with a controller alone. Turn it on beside `gaming`:

```sh
MODULES=(gaming couch)
```

- At login, and whenever the TV is plugged in or wakes, Steam opens in Big Picture
  on the TV, fullscreen, on its own workspace (`couch`). The desktop stays on your
  other screens.
- A game started while Big Picture is open (from Big Picture, or a tap in the
  companion app's Games tab) opens fullscreen on the TV and takes the focus, so it
  reads the controller.
- Steam Input drives Big Picture and every game: navigate, launch, and the guide
  button for Steam's overlay. Pair a Bluetooth controller in Big Picture
  (Settings > Controller); Steam's controller rules come with the
  `steam` package.

The TV is the first HDMI screen. To pick another, name it in your host's
`hosts/<name>/hypr.lua`, as `hyprctl monitors` prints it:

```lua
couch_screen = "desc:Hisense HISENSE 0x00000001"  -- or an output: "HDMI-A-1"
```

Nothing runs between these moments: Hyprland places the windows as they open, and
Steam is started only when the TV is there. Turn the module off to keep Steam from
starting at login.

## Anti-cheat boot (Easy Anti-Cheat v2)

Some games (Fortnite, for example) use EAC v2, which needs a locked-down boot:
Secure Boot on, TPM 2.0, a kernel and modules signed by a key Epic recognizes,
`lockdown=integrity`, BPF LSM, IOMMU on, and kexec disabled. Arch signs
nothing, so this boot uses CachyOS's Epic-recognized kernel through CachyOS's
signed systemd-boot. **Limine stays the default**: you boot the anti-cheat
kernel once with `BootNext` when you want to play, and every normal reboot
goes back to Limine.

```
power on ─► firmware ─► Limine (default, signed by your own sbctl key) ─► stock Arch kernel
                    └─► BootNext: "CachyOS EAC" ─► CachyOS-signed systemd-boot ─► linux-cachyos-eac
```

Same root filesystem, desktop and home directory; only the kernel differs.
This route is unsupported on plain Arch: CachyOS documents it for CachyOS
installs, and it can fail even when every step is done right.

Requirements: UEFI with Secure Boot and TPM 2.0, an ESP at `/boot`, Limine.
Today the package list (`packages/secureboot.txt`) covers NVIDIA GPUs on the
open modules only (Turing and newer, layer `gpu-nvidia-open`).

### Design choices

- **Only the `[cachyos]` repo, after `[extra]`.** pacman takes a package from
  the first repo that has it, so everything else keeps coming from Arch. Don't
  use `cachyos-repo.sh`: it puts its repos first and swaps in CachyOS's pacman.
- **No `cachyos-settings`.** It pulls in ananicy-cpp and sysctl and udev
  tweaks; only its `eac-setup` and `eac-status` scripts are needed, extracted
  into `/usr/local/bin`.
- **`limine-mkinitcpio-hook`.** Under Secure Boot, Limine refuses a kernel whose
  BLAKE2B hash in `limine.conf` is missing or wrong, so every kernel update must
  re-hash, re-enroll and re-sign. This hook is CachyOS's tooling for that, and
  `eac-setup` drives it. It takes over `limine.conf`; the old one is backed up.
- **The anti-cheat kernel command line lives only in its systemd-boot entry.**
  `module.sig_enforce=1` in the Limine entry would block unsigned DKMS modules.

### Setup: `scripts/secureboot`

One resumable script, run after `./install.sh` from a normal boot. Each run
reads the firmware state and does the next step, asking first, or prints the
BIOS or reboot step to do. The undo for every step is at the top of the
script. Universal escape hatch: Secure Boot OFF in the BIOS.

1. **Limine under limine-mkinitcpio-hook, anti-cheat kernel installed.** Writes
   `/etc/kernel/cmdline` from `/proc/cmdline`, then installs
   `packages/secureboot.txt`.
2. **Test boot, then make Limine the default.** `sudo efibootmgr --bootnext <Limine>`,
   reboot, re-run: it moves Limine first.
3. **Keys** (firmware in Setup Mode: clear the keys in the BIOS, change nothing
   else). `sbctl enroll-keys --microsoft --custom`, then Limine's config
   checksum is enrolled and signed. Never use `--firmware-builtin` (some
   boards, ASUS among them, ship duplicate keys that cause "Secure Boot
   Violation"), and never sign the cachyos-eac files by hand.
4. **Secure Boot on** in the BIOS. Never pick "Standard" mode: it restores the
   factory keys and wipes the CachyOS CA.
5. **The EAC entry.** `eac-setup` adds "CachyOS EAC" with `lockdown=integrity
   lsm=landlock,lockdown,yama,integrity,bpf iommu.passthrough=0 intel_iommu=on
   module.sig_enforce=1 sysctl.kernel.kexec_load_disabled=1`. Boot order unchanged.

Play: `sudo eac-setup boot`; check with `eac-status`. The game installs EAC
itself. Rescue: a Limine checksum failure stops inside Limine; turn Secure
Boot off or boot an Arch USB. After any manual edit of `/boot/limine.conf`,
run `sudo limine-enroll-config`.

### Anti-cheat boot as the default (optional)

`sudo scripts/eac-default on` puts "CachyOS EAC" first in the firmware
BootOrder and Limine second; `sudo scripts/eac-default off` restores Limine
first. Only BootOrder changes. Trade-offs: every boot runs linux-cachyos-eac
(no unsigned or DKMS modules, no hibernation, kernel updates follow CachyOS).

### Ongoing costs

- The anti-cheat NVIDIA module pins `nvidia-utils`, and
  `systemd-boot-cachyos-signed` pins `systemd`. When Arch moves ahead,
  `pacman -Syu` waits until CachyOS rebuilds. Wait; never force it.
- A firmware update can drop the "CachyOS EAC" entry: re-run `sudo eac-setup`.

### Troubleshooting

- GPU faults: `journalctl -b -1 -k | grep -i xid` (previous boot).
- A D3D12 game hangs with `Xid 109 ... CTX SWITCH TIMEOUT`: the NVIDIA
  workaround above applies; if it persists, try the game's DirectX 12 mode
  instead of its low-end or "Performance" renderer.
- Launcher environment changes apply only after fully quitting the launcher
  (it minimizes to the tray).

### Sources

- CachyOS wiki, Easy Anti-Cheat: https://wiki.cachyos.org/configuration/easy_anti_cheat/
- CachyOS wiki, Secure Boot: https://wiki.cachyos.org/configuration/secure_boot_setup
- NVIDIA open-gpu-kernel-modules #1628: https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1628
- Omarchy security manual: https://omarchy.org/manual/security/
