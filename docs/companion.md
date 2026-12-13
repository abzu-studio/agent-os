# Companion app

The companion app puts every desktop module on a tablet or laptop as a touch
surface: the mixer's faders, the task manager, Bluetooth, your agents'
sessions with Allow and Deny, the clipboard, the command palette, Dial
and more. It is a web app your machine serves on the local network, so there
is nothing to install from a store, and it looks and themes like the desktop.

![The companion app's Dial tab, and the Activity, AirDrop, Updates and Snapshots tabs](media/companion-tabs.png)

## Pair a device

1. On the desktop, open Dial, Companion (**Super+I**), or run `deck url`.
   It shows an address such as `http://192.168.1.20:7700/`.
2. Open that address in the browser of a tablet or laptop on the same network.
3. The desktop shows a six-digit code in a notification. Type it on the
   device. That device is now paired and stays paired.
4. Add it to the home screen so it opens full screen like an app: in Safari,
   Share, **Add to Home Screen**; in Chrome or Edge, **Install app**.

The address uses the machine's address on your network. Reserve that address
in your router (a DHCP reservation) so the home-screen app keeps working.

The bar's tablet outline, beside your agent's spark, lights up while a device
is connected.

## The tabs

| Tab | What it does |
|---|---|
| Home | The machine at a glance: agent sessions (answer their requests right there), CPU, memory, the workspace and focused window, the newest notifications |
| Glance | Every agent session with Allow and Deny, then the notification center |
| Fader | Every strip and bus of the mixer, live both ways; drag apps between Game, Chat and Music |
| Gauge | The task manager's graphs; tap one for its processes, hold End to stop one |
| Pair | Power, scan, connect, disconnect and forget devices |
| Scope | What voice is doing, the conversation and its settings; **Talk** is a tap of Super+Space (module `claude`) |
| Desktop | Workspaces as tiles, move the focused window, fullscreen, float, close, light or dark, lock |
| Post | The brief: what needs you, worth knowing, filed; all mail with search; read a thread, write or have the agent draft the reply, hold to send (module `post`) |
| Slate | The desktop's files, folders and shortcuts where they sit on the grid: tap one to open it on the desktop, send files from this device onto the desktop, free a workspace's windows (module `slate`) |
| Trellis | Your files and the network's shares as a graph: tap a folder to open it, drag, pinch to zoom, open a file on the desktop, the same graph settings panel (module `trellis`) |
| Tune | YouTube Music: now playing, your feed, Explore, library, history, likes, synced lyrics and an editable Up next (module `tune`) |
| Snip | The desktop's clipboard history; send text to the desktop's clipboard |
| Seek | The command palette; tap a result to run it on the desktop |
| Dial | Settings: display, sound, network, theme, updates, agent, modules, companion |
| Games | Your Steam games, last played first: tap one to play it on the desktop; **Open Steam**, **Big Picture** (module `gaming`) |
| Snapshots | System snapshots, and **Take a snapshot** ([snapshots](snapshots.md)) |
| Toss | Receive on or off, Accept or Decline, send received files on (module `toss`) |

Swipe in from the left or right edge for the next tab, or press Alt+Left and
Alt+Right on a laptop. Your agents' sessions show as live traces on every tab.
If the desktop stops answering, the last picture stays on screen, dimmed,
until it reconnects by itself.

To hide a tab, set it to `off` in `~/.config/deck/config`. Tabs for modules
you haven't turned on don't show.

## Security

- **Local network only.** The firewall opens the companion's port (7700) only
  to private and local addresses, and the app drops anything else.
- **Paired devices only.** Everything but the pairing page needs a paired
  device's key, kept in a cookie that other sites can't use. The machine
  stores only a hash of each key.
- **Codes are hard to guess and easy to see.** A code works for two minutes
  and three tries; after five wrong codes in a row, pairing pauses for an
  hour. Every code shows on the desktop, so someone guessing is seen.
- **Forget a device** in Dial, Companion (on the desktop or in the app):
  its connections close at once and it has to pair again.

The connection is plain HTTP on your own network. Don't open port 7700 on
your router.

## Cost

Nothing runs while no device is connected: systemd holds the port and starts
the companion server on the first connection, and it exits a minute after the
last device leaves. A tab starts its desktop side only while it is open.
Serving uses about 3 MB of memory.

## Turn it off

```sh
systemctl --user disable --now deck.socket
```
