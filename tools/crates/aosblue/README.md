# aosblue

The Agent OS Bluetooth panel: pair, connect, disconnect, trust and forget
devices, and let phones and tablets pair with this PC to play audio through
it.

![aosblue preview](preview.png)

- **Open it** with Super+` or the Bluetooth rune in [aosbar](../aosbar)
  (top right): it is a module, tiled with the others on their shared
  workspace (`name:modules`), filling its tile (rows span its width, text grows up to 1.5x). Esc closes it.
- **Power switch** in the header turns the radio on and off.
- **My devices:** paired devices, connected first, with battery where the
  device reports it. Connect or Disconnect, Trust (a trusted device may
  connect on its own) and Forget.
- **Search for devices** lists named devices nearby, strongest signal
  first, each with **Pair**. While searching, the PC is also visible and
  pairable as its hostname, so a phone or tablet can find it.
- **Pairing requests** from a phone show the code to compare, with Pair and
  Reject. Keyboards get the code to type in the status line.
- Anything paired while the panel is open is trusted, so it reconnects
  later, with the panel closed.

## Phone and tablet audio

The PC is an A2DP receiver out of the box: BlueZ plus PipeWire's Bluetooth
plugin (in `pipewire-audio`) register the audio sink role, nothing to
configure. Pair the phone, then pick this PC as the speaker on it. Its sound
arrives as a playback stream named after the phone, so it shows in
[aosmix](../aosmix)'s **Now playing** tray like any app: drag it onto the
Music strip (or Game, Chat) to mix it, and WirePlumber remembers that for
the device.

## How it works

One process, open only while you use it: an xdg-shell window laid out for
its tile, drawn into a shared-memory buffer (same stack as aosmix, no toolkit, no GPU) and a
hand-written D-Bus client on the system bus (`src/dbus.rs`, std
`UnixStream`, no libdbus, no async runtime). It loads BlueZ's objects once
(`GetManagedObjects`), then follows its signals; the panel grows and shrinks
to fit what it shows. While open it is BlueZ's default pairing agent
(`org.bluez.Agent1`, DisplayYesNo). Calls never block the panel: replies
arrive in the same `poll(2)` loop, and the device shows "Connecting…" until
then.

The D-Bus client and the BlueZ model (`src/bluez.rs`) are the crate's
library, which aosbar links for its icon: it follows the same signals on
its own connection, so no daemon runs for Bluetooth beyond `bluetoothd`. The
bar only watches (its calls carry D-Bus's NO_AUTO_START), so `bluetoothd`
starts when the panel, the companion's tab or a device first needs it, not at
login. A call waits at most 25 s for its reply.

| | aosblue |
|---|---|
| Closed | nothing running |
| Open | ~5 MB RSS, idle in `poll(2)` |
| In aosbar | one extra socket in its `poll(2)`; wakes only on BlueZ signals |

Dependencies: `smithay-client-toolkit`, `ab_glyph`, `rustix` (shared with
aosbar and aosmix). Runtime: `bluez` (`bluetooth.service`).

## Install

`install.sh` covers it: `bluez` is in `packages/pacman.txt` (bluetoothd
starts on demand over D-Bus), and `tools`
builds `~/.local/bin/aosblue` and links `aosblue.desktop` into the launcher.

`aosblue --preview out.ppm` renders the panel with sample devices, without
Wayland or Bluetooth.

## Remove

```sh
rm ~/.local/bin/aosblue ~/.local/share/applications/aosblue.desktop
```
