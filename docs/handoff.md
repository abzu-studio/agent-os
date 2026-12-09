# Handoff (state on 2026-12-09)

Read with `CLAUDE.md`. Details: `fortnite-eac.md`, `1password.md`.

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
- Fortnite full match in Performance mode with the vkd3d workaround (launch and lobby work, audio output opens; see `fortnite-eac.md` "Game tuning")
- 1Password CLI sign-in and Brave extension, keyring warning gone

## Open
NVIDIA env vars, firewall, Nerd Font, btrfs subvolumes/snapshots,
dunst and nm-applet autostart, playerctl, boot time.

## Careful
- Never restore factory Secure Boot keys or sign the cachyos-eac files by hand.
- After editing `/boot/limine.conf`, run `sudo limine-enroll-config`.
- The old "UEFI OS" boot entry is unsigned and stale; to use it turn Secure Boot off.
- Don't force pacman past the NVIDIA/systemd version pins.
- Agents have passwordless sudo here (`sudo -n true`); still ask before boot changes.
