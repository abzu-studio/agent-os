# themes

One folder per theme with a `colors.toml` in Omarchy's format
(github.com/basecamp/omarchy, MIT); the non-default palettes are copied from
there, so any Omarchy theme folder drops in as is.

`scripts/theme [name]` switches (no name: pick in wofi, SUPER + CTRL + T):

| What | How it follows the theme |
|------|--------------------------|
| Window borders | hyprland.lua reads `accent` and `green` on reload |
| Wallpaper | keywall redraws on reload |
| Terminal (kitty) | `templates/kitty.conf`, kitty reloads on SIGUSR1 |
| Launcher, cheatsheet, theme picker (wofi) | `templates/wofi.css` -> `~/.config/wofi/style.css` |
| Notifications (dunst) | `templates/dunst.conf` -> `~/.config/dunst/dunstrc`, `dunstctl reload` |
| GTK apps | `mode` sets Adwaita dark or light via gsettings; `templates/gtk.css` squares every corner |
| Qt/KDE apps (Dolphin, polkit agent) | `templates/agent-os.colors` copied to `~/.config/kdeglobals`; KF6 applies it, no extra package. Restart the app to see it |
| ly login screen | Automatic after a one-time `sudo scripts/ly-theme --install` (root-owned helper + sudoers rule for it alone). Edits 5 colour keys in `/etc/ly/config.ini`, keeps `config.ini.agent-os-orig` for rollback |

Templates use `{{ key }}` (`#rrggbb`) or `{{ key_rgb }}` (`r,g,b`) for any colors.toml key and render into
`~/.config/agent-os/current/`. Top bar and audio mixer read the theme
themselves.
