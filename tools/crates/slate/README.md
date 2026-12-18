# slate

A desktop on every empty workspace (module `slate`). Hyprland tiles windows, so
most desktops never show; Slate makes the one you see on a new or empty workspace
a real one, the way Windows has it: your files, folders and app shortcuts on a
grid over the wallpaper, arranged by dragging, opened with a double-click, and
handed to and from any app by drag and drop.

![Slate: app shortcuts, folders and files on the grid, a folder chosen, another lit as a drop target, the desktop menu open](preview.png)

## Use it

The desktop is the Desktop folder (`~/Desktop`, or `XDG_DESKTOP_DIR`): whatever is
in it shows, and whatever you do on the desktop happens to it, so a file manager,
a download or a script sees the same thing.

- **Double-click** (or Enter) opens an item: a folder in the file manager, a file
  in its app, a shortcut runs its app.
- **Drag** items to arrange them; they snap to the grid and stay where you leave
  them (`~/.config/slate/layout`). Drop them **on a folder** to move them in, or
  **on an app shortcut** to open them with that app.
- **Drag them out** to any app (a file manager, a browser's upload, a chat) as
  files. **Drop files in** from any app: from a file manager they move (as on
  the same drive in Windows), from a browser they are copied, and a dropped web
  link becomes a shortcut to the page.
- **Select** with a click, add with Ctrl+click, sweep a rectangle over the empty
  desktop, Ctrl+A for all; the arrows move between items.
- **Right-click** an item for Open, Rename (or F2) and Move to trash (or Delete);
  the empty desktop for New folder, Terminal here, Open Desktop folder, Sort by
  name, type or date, and Free windows here.
- **App shortcuts** are `.desktop` files: copy one from
  `/usr/share/applications` to the Desktop folder (or drag it there from a file
  manager). Each gets a glyph of the kit's typeface for the app it runs.

## Free workspaces

**Super+Shift+V** (or *Free windows here* in the desktop's menu, or the companion
app) frees the workspace you are on: every window on it floats, and new ones open
floating, as on a stacking desktop. Drag a window with Super and the left button,
resize it with Super and the right. Press it again to tile them back; a window you
floated yourself stays floating. Freed workspaces are kept by name in
`~/.config/slate/free`.

**Super+D** goes to an empty workspace: the desktop.

## Companion app

The **Slate** tab shows the desktop's items where they sit on its grid; tap one to
open it on the desktop. **Send files to the desktop** uploads from the phone,
tablet or laptop straight onto it, and each workspace can be freed or tiled from
there.

## How it works

One Wayland layer-shell surface on the bottom layer: over the wallpaper, under
every window, beside the bar. It is drawn with the kit (`ink`) at the screen's
exact scale and sleeps in poll(2) on the Wayland socket, the Desktop folder's
inotify watch and the theme watch: nothing runs while nothing changes, and the
shared-memory buffer is freed two seconds after the last frame. Drag and drop is
Wayland's own (`text/uri-list`); copies and moves run as `cp` and `mv` on their
own, so a large copy never holds the desktop up. Move to trash uses `gio trash`.
The free workspaces are a few lines of Hyprland's Lua config
(`dotfiles/hypr/slate.lua`), with no process of their own.

```sh
slate                          # the desktop (Hyprland starts it)
slate --preview out.ppm 900x460@2   # draw a sample desktop to an image
slate --feed                   # the companion tab's view (deck runs it)
```
