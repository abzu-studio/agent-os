# Handoff (state on 2026-12-09)

Read with `CLAUDE.md`. Details: `system-audit.md`, `fortnite-eac.md`, `1password.md`.

## Machine
ASUS G15CE, i7-11700F, RTX 3070, 32 GB, 3440x1440@165. Arch, Hyprland 0.57 (Lua config),
Limine, ly. Secure Boot is ON with our own sbctl keys, Microsoft's and the CachyOS EAC CA.

## Done
- keybind wallpaper (`keywall`, autostarted; redraws on config reload),
  themes (`themes/`, Omarchy format; SUPER+CTRL+T or `scripts/theme NAME`) recolour
  borders, wallpaper, kitty, wofi, dunst and GTK,
  SUPER+H keybind cheatsheet, SUPER+R wofi launcher, SUPER+A Claude app
- 1Password app, CLI, SSH agent; gnome-keyring; PipeWire audio packages
- Fortnite EAC boot: `eac-status` passed. `sudo eac-setup boot` to play, normal reboot to leave
- Epic Games Launcher AppImage in `~/Applications`

## Not confirmed
- Fortnite installing and launching
- Audio playback, 1Password CLI sign-in and Brave extension, keyring warning gone

## Open (from the audit)
NVIDIA env vars, firewall, Rust toolchain, Nerd Font, btrfs subvolumes/snapshots,
dunst and nm-applet autostart, playerctl, boot time.

## Careful
- Never restore factory Secure Boot keys or sign the cachyos-eac files by hand.
- After editing `/boot/limine.conf`, run `sudo limine-enroll-config`.
- The old "UEFI OS" boot entry is unsigned and stale; to use it turn Secure Boot off.
- Don't force pacman past the NVIDIA/systemd version pins.
- Agents can't run sudo here: write a script and let the user run it.
