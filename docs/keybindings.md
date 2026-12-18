# Keybindings

**Super** is the Windows key. **Super+H** shows every keybind of your running
desktop, searchable, and the palette (**Super+K**, Keys) runs any of them.
The keybinds wallpaper (**Super+Shift+W**) keeps them on screen.

## Essentials

| Keys | Does |
|---|---|
| **Super+K** | Command palette: apps, windows, settings, keybinds, files, ask your agent |
| **Super+R** | The palette on its app list |
| **Super+H** | Every keybind (press again or Esc to close) |
| **Super+I** | Dial |
| **Super+Q** | Terminal |
| **Super+E** | File manager |
| **Super+L** | Lock the screen |
| **Super+M** | Log out |

## Your agent

| Keys | Does |
|---|---|
| **Super+A** | Open your AI agent: its desktop app, else a terminal |
| **Super+Space** | Talk to Agent OS: hold and speak, or tap, speak, tap again (module `claude`) |
| **Super+Print** | Select a region of the screen and ask your agent about it |

## Windows

| Keys | Does |
|---|---|
| **Super+C** | Close the window |
| **Super+F** | Fullscreen |
| **Super+V** | Float or tile the window |
| **Super+W** | Float the window at the next aspect ratio (16:9, 4:3, 21:9, 32:9), centred; after the last, tile it again |
| **Super+J** | Switch the split between side by side and stacked |
| **Super+P** | Pseudo-tile: keep the window's own size inside its tile |
| **Super+Arrows** | Move focus left, right, up or down |
| **Super+Left drag** | Move a window |
| **Super+Right drag** | Resize a window |

## Workspaces

| Keys | Does |
|---|---|
| **Super+1** to **Super+0** | Go to workspace 1 to 10 |
| **Super+Shift+1** to **Super+Shift+0** | Move the window to workspace 1 to 10 |
| **Super+Scroll** | Next or previous workspace |
| **Super+S** | Show or hide the scratchpad |
| **Super+Shift+S** | Move the window to the scratchpad |
| **Super+`** | The modules workspace: mixer, task manager, Bluetooth and voice side by side, started as you arrive |

## Notifications and media

| Keys | Does |
|---|---|
| **Super+N** | Notification center |
| **Super+Shift+N** | Show or hide the live cards (player and agent sessions) |
| Media keys | Play or pause, next and previous track, for whatever is playing |
| Volume keys | Volume up, down, mute; mic mute |
| Brightness keys | Brightness of every screen, laptop panels and external monitors alike |

## Screenshots and clipboard

| Keys | Does |
|---|---|
| **Print** | Capture a region: copied, and saved to `~/Pictures/Screenshots` |
| **Shift+Print** | Capture the whole screen |
| **Ctrl+Print** | Copy the text in a region (recognized on your machine) |
| **Super+Print** | Ask your agent about a region |
| **Super+Ctrl+V** | Clipboard history |

## Look

| Keys | Does |
|---|---|
| **Super+Shift+T** | Light or dark, until the next scheduled switch |
| **Super+Ctrl+T** | Pick a theme |
| **Super+Shift+W** | Wallpaper: Depth or the keybinds |

## Modules

| Keys | Module | Does |
|---|---|---|
| **Super+O** | `post` | Post, mail: the brief, then one thread at a time; Tab for all mail, ? for its keys |
| **Super+D** | `slate` | Desktop: go to an empty workspace |
| **Super+Shift+V** | `slate` | Free the workspace's windows (they float), or tile them again |
| **Super+G** | `trellis` | Trellis: your files and the network's shares as a graph |
| **Super+Y** | `tune` | Tune, YouTube Music: your feed, search and play |
| **Super+Shift+Space** | `1password` | 1Password quick access |
| **Super+Shift+P** | `1password` | Open 1Password |

## Change a keybind

Keybinds live in the Hyprland config in the repository,
`dotfiles/hypr/hyprland.lua`, and in one file per module
(`dotfiles/hypr/<module>.lua`). For your own machine, add binds to your host's
`hosts/<name>/hypr.lua`, which loads last:

```lua
hl.bind("SUPER + D", hl.dsp.exec_cmd("dolphin ~/Downloads"), { description = "Downloads" })
```

Run `hyprctl reload` to apply it. A `description`
puts the bind in **Super+H**, the palette and the keybinds wallpaper.
