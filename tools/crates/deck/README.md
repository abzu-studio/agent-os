# deck

The Agent OS companion app: a web app the machine serves on the LAN for any
phone, tablet or browser, added to the home screen so it opens full screen
like an app. Each tab
is a module you switch on or off, one for each desktop module: Home, Fader (mixer),
Gauge (tasks), Pair (Bluetooth), Scope (voice), Desktop, Tune (music), Snip (clipboard),
Seek (palette), Dial (settings), Glance (activity), Snapshots, Toss (AirDrop), Beam (cast),
Post (mail), Trellis (files as a graph) and Slate (the desktop).

![A tour of the companion app's tabs](../../../docs/media/companion-tour.gif)

## Use it

```sh
deck url      # prints http://<this machine>:7700/ (also in Dial, Companion)
```

Open that address in the browser of a phone, tablet or laptop and add it to
the home screen (Safari: Share, **Add to Home Screen**; Chrome: **Install
app**). The first time, it asks for a code: the desktop shows a six-digit
code as a notification; type it, and that device is paired. It keeps its own
random key in a cookie and stays paired until you forget it.

**Dial, Companion** (desktop and the companion's own Dial tab) lists
the paired devices; **Forget** closes that device's connections at once and
sends it back to the code. A code works for two minutes and three tries, a
new one comes at most once a minute, and after five codes guessed wrong in
a row pairing pauses for an hour. Every code shows on the desktop, so someone
guessing is seen. Paired devices live in `~/.local/state/deck/devices`
(mode 0600), which holds only a hash of each key.

The address uses the machine's DHCP address, so reserve it in the router to
keep the home-screen app working.

The top bar's tablet outline, right of your agent's spark, lights up while the companion app
is connected. The home-screen icon is the same tablet, drawn in the theme's
colours when it is fetched (`icon.png`).

**Moving around**: the tab strip scrolls sideways when the tabs outrun the
screen; the open tab's marker springs to it. Swipe in from the left or right
edge for the tab beside it (the next tab's name waits at the edge), or press
Alt+Left/Right on a laptop. Tabs slide in and out on ink's critically
damped spring, and every tap ticks the finger (vibration on Android, the
switch haptic on iOS 18 and later). Right of the tabs, every AI agent session
on the desktop is a still scope trace (spikes while it works, a square wave
when it waits for you, flat when done) on every tab; tap one for Activity. If
the desktop stops answering, the last picture stays on screen, dimmed, under
**Reconnecting**, and comes back by itself. A tab's script is fetched once,
so after the first second every switch is instant.

**Setup tab** (module `welcome`): the first-run setup, the same steps as the
desktop's (network, agent, modules, theme, companion, backups) with Back, Next
and Skip. It is first while the setup waits, so a device paired during it
lands there, and it goes away once the setup is finished on either side. Its
page and module are the Dial tab's, shown as steps.

**Home tab**: the machine at a glance. Each agent session with its trace and
state, and a permission request answered right there (Deny, Allow); CPU as a
big number over the last minute's trace, memory as a segmented meter, load and
uptime (tap for Task); the workspace and focused window with Light/Dark and
Lock; the newest notifications (tap for Activity); and every tab as a
numbered tile. Its own numbers are four reads of `/proc` a second while it is
open; the rest follows the Activity and Desktop modules, so each number has one
source.

**Fader tab**: every strip and bus of fader, live both ways with the desktop
window. Drag a fader from where your finger lands (several at once), double-tap
to reset; tap a strip's name for its gate, compressor, pan and EQ. Drag an app
from **Now playing** onto Game, Chat or Music, or back onto the tray to send it
straight to the device. Tap a hardware strip's device line for its
device list (Default, None, every device, as in the window). Tap a preset to
load it, hold it to save.

**Gauge tab** ([gauge](../gauge/README.md)): the four graphs, CPU as LED
columns, memory as a waffle, GPU as an area and the one power total as bars.
CPU, memory and GPU show the AI agents' part in yellow, with its own number,
and agent processes are named in yellow. Tap a graph for its processes, most first; hold a row's End to stop it, and
again for kill -9. deck runs `gauge --feed` only while the tab is open, so
gauge keeps its own access to the power counters.

**Pair tab** ([pair](../pair/README.md)): power and Scan, your
devices and the ones nearby. Tap one to connect or disconnect (a new one
pairs, is trusted, then connects); hold it to forget it. Devices that need a
code confirmed pair from the desktop panel, which holds the pairing agent.

**Scope tab** ([scope](../scope/README.md), module `claude`): what voice is doing, the
conversation with the figures the agent drew, and its settings (voice, Claude
model, spoken or text replies), as the parley module. **Talk** starts or
stops listening, as a tap of Super+Space; the field under the conversation
takes a typed request instead.

**Desktop tab**: on a laptop, the battery's charge (as in the bar); workspaces 1-9 as large tiles showing what is on each; tap
one to go there (the modules workspace is the tile below), or tap
**Move to workspace** first to send the focused window
there instead. The focused window's fullscreen and float toggles, and hold to
close it. Beside Modules, one tile flips light/dark, as the bar's sun/moon
does, and **Lock** locks the desktop, as Super+L does (unlocking takes the
password at the desktop). Driven over Hyprland's IPC; the event socket is read only while the
tab is open.

**Slate tab** (module `slate`, [slate](../slate/README.md)): the desktop's
files, folders and app shortcuts, each where it sits on the desktop's grid; tap
one to open it on the desktop. **Send files to the desktop** uploads files from
this device straight onto it. Under *Workspaces*, tap one to free its windows
(they float, as on a stacking desktop) or tile them again. `slate --feed` runs
only while the tab is open.

**Games tab** (module `gaming`, [gaming](../../../docs/gaming.md)): the
desktop's Steam games, last played first, with their size; tap one to play it on
the desktop (Steam starts first if it is closed), or **Open Steam** and **Big
Picture** for the couch. Read from Steam's own library files, so it needs no
Steam account access; shows only where Steam is installed.

**Tune tab** (module `tune`, [tune](../tune/README.md)): YouTube
Music's now playing with seek, transport, like and volume. On the right:
search, your home feed (shelves of songs, mixes and albums), Library (your
account's playlists), Likes and Up next. Tap a song to play it with its radio;
an album or playlist opens, and its songs play on through it, as liked songs
play on through your likes. Sign in from Library: Google's sign-in page opens
on the desktop.

**Snip tab** ([snip](../snip/README.md)): the desktop's clipboard
history, newest first, live. Tap an entry to copy it on the desktop again,
× to forget it. Write or paste text to send it to the desktop clipboard,
capture the desktop's focused screen, or hold to clear the history.

**Seek tab** ([seek](../seek/README.md)): the desktop's command palette.
Search apps, open windows, settings, keybinds, recent files and the clipboard
with the same fuzzy matching (matched letters lit), filter by kind, and tap
one to see it large beside the list: its facts, text, workspace map or
colours, its actions, and a box to ask your agent about it. Tap it again to
run it on the desktop (a keybind is pressed there, as if typed). On a narrow
screen a tap runs it straight away. Sums and conversions answer as you type
(worked out by seek's calculator inside deck), and with a query the last
row asks your AI agent: it opens on the desktop with it.

**Glance tab** (module `activity`, [glance](../glance/README.md)): what
each AI agent session on the desktop is doing (any agent), with Allow and Deny on a
permission request, then the notification center: tap a notification to open
it, × to dismiss it, its action buttons, or Clear all. It follows glance's
`org.agentos.Live` D-Bus interface, so the desktop and the tablet always agree.

**Snapshots tab** ([snapshots](../../../docs/snapshots.md)): the system
snapshots, newest first, each named by what came next ("Before pacman -Syu")
with the packages it changed. **Take a snapshot** takes one now; it is in the
boot menu by the time the list shows it. snapper answers for users in `wheel`.

**Toss tab** (module `toss`, [toss](../toss/README.md)): turn
receiving on for 10 minutes or off, Accept or Decline what an iPhone, iPad or
Mac sends (the same prompt as the desktop's notification), and the files and
links received: tap one to open it on the desktop, or **AirDrop…** to send it
on to a device nearby.

## Modules

`~/.config/deck/config` (linked from `dotfiles/config/deck/config`):

```
setup = on
home = on
mixer = on
task = on
bluetooth = on
voice = on
desktop = on
music = on
activity = on
```

An off module serves nothing. An on module starts when the companion app opens its tab
and stops when the last client leaves it, so modules never all start together
and an unopened tab costs nothing. A module is one Rust file implementing
`Module` (`hello`, `msg`, `tick`) plus its own script in `web/`, listed in
`MODULES` in `src/main.rs`; the page loads a tab's script only when the tab is
opened.

## How it works

```
phone/tablet ──HTTP/WebSocket──> deck.socket :7700 ──> deck ──mmap──> fader engine
```

- **On demand.** systemd holds the port (`deck.socket`) and starts deck on
  the first connection. With no client for a minute it exits, so nothing runs
  while the companion app is away.
- **One small process.** Single-threaded, blocked in `poll(2)` on the listener
  and the clients; it ticks (30 times a second) only while a module tab is
  open. The page, the scripts and the WebSocket are written by hand: no HTTP
  framework, no async runtime. SHA-1 and base64 for the handshake are 40 lines.
  ~2.7 MB RSS while serving.
- **Mixer over shared memory.** The mixer module maps fader's state page
  directly: a fader move is one atomic store, picked up by the engine on its
  next quantum. Meters have their own copy for deck, so the window and the
  companion app never steal each other's peaks. Messages are a few bytes of binary;
  meters are 25 bytes per frame and only sent when they move.
- **LAN only, paired devices only.** Peers outside private, link-local and
  loopback addresses are dropped; everything but the pairing page needs a
  paired device's cookie (`HttpOnly`, `SameSite=Strict`), and a WebSocket from
  another site's page is refused. Plain HTTP, so no service worker (browsers
  allow one only over HTTPS); the manifest (full screen where the browser
  allows it, in the theme's colours, with a vector icon that fits any launcher
  mask) and Apple's meta tags make the standalone app.
- **Theme.** The page's colours are the active theme's `colors.toml`, read on
  every page load. Square corners, monospace, like the rest of Agent OS.

Dependencies: `fader` (the shared state), `pair` (its D-Bus client) and
`rustix` (`poll`, `kill`), all already in the workspace. Voice settings are
read and written with scope's own `conf.rs`, included by path.

## Install

`install.sh` covers it: `tools` builds `~/.local/bin/deck` and enables
`deck.socket`; `links` links the units and the config. On a running system:
`systemctl --user start deck.socket`. The firewall (`dotfiles/etc/nftables.conf`)
opens TCP 7700 to the local network only.

To turn the companion off: `systemctl --user disable --now deck.socket`.
