# themes

One folder per theme with a `colors.toml` in Omarchy's format
(github.com/basecamp/omarchy, MIT); the non-default palettes are copied from
there. `~/.config/claude-os/theme` links to the active one.

`scripts/theme [name]` switches (no name: pick in wofi, SUPER + CTRL + T).
It relinks and runs `hyprctl reload`: hyprland.lua recolours the window
borders and keywall redraws the wallpaper. Keys used: `accent` and `green`
(the border gradient), the `*_background` and `*_foreground` shades.
