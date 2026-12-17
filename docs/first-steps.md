# First steps

Your first ten minutes on Agent OS. Every step here can also be done from the
command palette (**Super+K**): type what you want.

## Log in

The ly login screen starts the Hyprland desktop. Your login password also
unlocks the keyring, where Brave and other apps keep their secrets
([secrets](secrets.md)). Across the top is the bar: workspaces on the left
(hover one for a preview); your agent's spark in the centre (click it to open
your agent), with how many agent sessions are at work and the companion app's
tablet beside it; on the right the notification bell, light/dark, Bluetooth,
the battery on a laptop, and the clock.

The screen locks after 5 idle minutes, or with **Super+L**. It never locks
under a fullscreen game or video.

## Find your way: three keys

| Keys | Opens |
|---|---|
| **Super+K** | The command palette: apps, open windows, settings, keybinds and recent files in one box. Anything it doesn't find is a question for your agent |
| **Super+H** | Every keybind, searchable |
| **Super+I** | Dial |

**Super+Q** opens a terminal (kitty), **Super+E** the file manager (Dolphin),
**Super+R** the palette on its app list, and **Super+C** closes a window. The
full list is in [Keybindings](keybindings.md).

## Connect to Wi-Fi

Dial, Network (**Super+I**). A new secured network asks for its password
in a terminal. A cable needs nothing.

## Sign in to your agent

Agent OS installs Claude Code by default. Open it once to sign in:
**Super+A** opens your agent (its desktop app if it has one, else a terminal),
or type `claude` in a terminal. Follow its sign-in, then it is ready
everywhere: the palette's last row, **Super+Print** on a screenshot, and voice.

To use another agent (Codex, Gemini CLI or your own), turn on its module and
pick it in Dial, Agent. See [Agents](agents.md).

## Talk to it

Hold **Super+Space** and speak, or tap it, speak, and tap again. Scope opens
over your desktop, which falls out of focus but stays in use: your words appear as you say
them, a window you name stays sharp where it stands, the agent's beam then draws
what it is acting on, live, and the reply is spoken with its words on screen, with a drawing of the answer when one fits. Speech is recognized on your machine. Voice is part of
the `claude` module and drives Claude Code; the first press loads the speech
models, which takes a few seconds.

## Make it yours

- **Light or dark:** **Super+Shift+T**. By default the theme follows a
  day/night schedule; Dial, Theme sets the times or turns it off.
- **Theme:** **Super+Ctrl+T** picks from every theme in the repository.
- **Wallpaper:** **Super+Shift+W** switches between Depth and a wallpaper
  that lists your live keybinds.
- **Displays:** Dial, Display: resolution, refresh rate, scale,
  brightness, night light, adaptive sync and HDR. Every screen already runs at
  its fastest refresh rate.
- **Reopen apps at login:** Dial, Session.

## Turn on what you need

Dial, Modules lists the optional features, each with one line on what it
adds: updates, backups, power profiles, gaming, AirDrop, YouTube Music,
1Password and more. Turn them on, then **Install now**. See
[Modules](modules.md).

We recommend `updates`, which makes updating one command with a snapshot first
and rolls itself back if the desktop stops starting.

## Pair the companion app

On a tablet or laptop on the same network, open the address shown in
Dial, Companion (or run `deck url`), type the six-digit code the desktop
shows, and add the page to the home screen. Every desktop module is now a
touch surface. See [Companion app](companion.md).

## Keep it healthy

```sh
agent-os check     # prints only problems
agent-os update    # with module updates: a snapshot, the update, and the changelog
```
