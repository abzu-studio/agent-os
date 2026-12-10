# themes

One folder per theme with a `colors.toml` in Omarchy's format
(github.com/basecamp/omarchy, MIT); the non-default palettes are copied from
there, so any Omarchy theme folder drops in as is.

`scripts/theme [name]` switches (no name: pick in wofi, SUPER + CTRL + T):

| What | How it follows the theme |
|------|--------------------------|
| Top bar, panels, cards, wallpaper | the Rust tools read `colors.toml` themselves; keywall redraws on reload |
| Terminal (kitty) | `templates/kitty.conf`, kitty reloads on SIGUSR1 |
| Launcher, cheatsheet, theme picker (wofi) | `templates/wofi.css` -> `~/.config/wofi/style.css` |
| Notifications (dunst) | `templates/dunst.conf` -> `~/.config/dunst/dunstrc`, `dunstctl reload` |
| Lock screen (hyprlock) | `templates/hyprlock.conf` -> `~/.config/hypr/hyprlock.conf`, read at each lock |
| GTK apps | `mode` sets Adwaita dark or light via gsettings; `templates/gtk.css` squares every corner |
| Qt/KDE apps (Dolphin, polkit agent) | `templates/agent-os.colors` copied to `~/.config/kdeglobals`; KF6 applies it, no extra package. Restart the app to see it |
| ly login screen | Automatic after a one-time `sudo scripts/ly-theme --install` (root-owned helper + sudoers rule for it alone). Edits 5 colour keys in `/etc/ly/config.ini`, keeps `config.ini.agent-os-orig` for rollback |

Templates use `{{ key }}` (`#rrggbb`) or `{{ key_rgb }}` (`r,g,b`) for any colors.toml key and render into
`~/.config/agent-os/current/`. Top bar and audio mixer read the theme
themselves.

## Light and dark on a schedule

`scripts/daynight` switches to the light theme at 07:00 and the dark one at
19:00 (system time zone). `agent-os-daynight.timer` fires at those times
(`Persistent`, so a switch missed while logged out or asleep happens at the
next login or resume) and `agent-os-daynight.service` also runs at login. It
is a oneshot: nothing stays running.

- Times and fallback themes: `themes/daynight.conf` holds the distro
  defaults; put overrides in `~/.config/agent-os/daynight.conf` (same
  `KEY=value` lines, `AUTO=0` turns it off). Custom times become a timer
  drop-in the next time it runs, or run `scripts/daynight` once.
- Each mode remembers its theme: pick any theme with the picker and it becomes
  the theme for its mode (`~/.config/agent-os/theme-light`, `theme-dark`).
  Defaults: `agent-os-light` by day, `agent-os` at night.
- `scripts/daynight light|dark|toggle` switches now (the bar's sun/moon,
  Super+Shift+T and the companion app's Desktop tab run `toggle`). A switch by hand holds
  until the next scheduled one, logins included (`~/.config/agent-os/daynight-hold`);
  with no argument it goes by the clock.
- Every Agent OS window (bar, mixer, task manager, Bluetooth, voice, music)
  recolours at once: each watches `~/.config/agent-os` for the theme link.
- Under a fullscreen game (content type `game`, or a `.exe` / `steam_app_`
  window) it waits for the game process to exit (`pidwait`, no polling).

What follows: everything in the table above, plus Brave, Chromium, Firefox and
Electron apps, which read `color-scheme` from the Settings portal
(`xdg-desktop-portal-gtk`; Brave's theme must be "Same as device"), and the
companion app (aospad), which reconnects and recolours after each switch.
aosmix and aosblue take the theme when they open; aostop also when it is shown again.
