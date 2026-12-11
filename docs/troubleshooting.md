# Troubleshooting

Start with the health check. It prints only problems, so no output means the
machine matches the repository and every service is fine:

```sh
agent-os check
```

| Line | Means | Fix |
|---|---|---|
| `+ package` | Installed, but no list in the repository asks for it (often a module you turned off) | Keep it, or `sudo pacman -Rns package` |
| `- package` | Listed, but not installed | `~/agent-os/install.sh` |
| `! path` | A config isn't linked or copied from the repository, or a module that is off left it | `~/agent-os/install.sh` |
| `~ unit` | A service isn't in the state the repository gives it | `~/agent-os/install.sh units` |
| `x failed: unit` | A service failed | `journalctl -b -u unit` (system) or `journalctl --user -b -u unit` (yours) |
| `x hyprland.lua: ...` | The desktop's config has an error | The message names the file and line; often a host's `hypr.lua` |

`install.sh` is safe to re-run at any time and fixes most of what `check`
reports.

## The machine doesn't boot, or the desktop doesn't start

**After an update.** With the `updates` module, the earlier versions come back
by themselves when the desktop fails to start three times in a row. To go
back yourself: restart, open **Snapshots** in the boot menu and pick the
snapshot from before the update; it boots as it was. To keep it, run
`sudo limine-snapper-restore` from there and restart. See
[Snapshots](snapshots.md) and [Updates](updates.md).

**Black screen at the login screen or after logging in.** Switch to a console
with **Ctrl+Alt+F2**, log in, and look at what went wrong:

```sh
journalctl -b -p err                 # this boot's errors
agent-os hardware --about            # the GPU and driver Agent OS detected
tail -50 "$XDG_RUNTIME_DIR"/hypr/*/hyprland.log   # the desktop's own log
```

On NVIDIA, check that the driver loaded for the running kernel:
`lsmod | grep nvidia`. A kernel without its driver is named by `install.sh`;
running it again installs the missing piece.

**No boot menu.** If the anti-cheat boot is your default (module `gaming`), the
machine skips the Limine menu: pick **Limine** in the firmware's boot menu
while it starts. Never restore the firmware's factory Secure Boot keys on a
machine set up by `scripts/secureboot`; see [Gaming](gaming.md).

## Updates

- **`agent-os update` stopped before changing anything.** It checks first:
  power on a laptop, 2 GB free, no other pacman running, and a clone that can
  move forward cleanly. The message says which; fix it and run it again.
- **pacman refused** a conflict or a version pin: nothing was changed. Agent OS
  never forces pacman. Wait for the next release, or read the conflict and
  resolve it by hand.
- **A package hook failed** (an initramfs, a boot entry): the update says so and
  doesn't ask for a restart. Fix that first: `/boot` may be behind the system.
- **Put the earlier versions back:** `agent-os update rollback`.

## Desktop

| Problem | Try |
|---|---|
| A keybind does nothing | **Super+H** lists the binds actually loaded. A module's binds exist only with the module on |
| The bar, a panel or the notification center is gone | Log out (**Super+M**) and back in. If it stays gone, `agent-os check` names what failed |
| A monitor runs at the wrong resolution or refresh rate | Settings, Display. Choices are saved in your host's `hypr.lua` |
| External monitor brightness doesn't change | Turn on DDC/CI in the monitor's own menu |
| The screen locks during a video | It shouldn't under a fullscreen video or game; report it with the app's name |
| Apps don't reopen at login | Settings, Session is on; games and module windows are never reopened |

## Sound and Bluetooth

- **No sound, or the wrong device.** Settings, Sound picks the output and
  microphone (the same choice as the mixer's). The mixer (**Super+`**) shows
  every strip with live meters, so you can see where sound stops.
- **A Bluetooth device won't pair.** Pair it from the Bluetooth panel on the
  desktop, which handles devices that ask to confirm a code. Hold a device to
  forget it, then pair it again.

## Your agent

- **Super+A or the palette opens the wrong agent:** Settings, Agent, or
  `aosagent use <id>`. `aosagent list` shows which agents are installed.
- **"command not found" for your agent:** turn on its module and run
  `install.sh`; Claude Code is installed to `~/.local/bin/claude`.
- **No live cards for a session:** cards come from hooks installed by the
  agent's module, so an agent installed by hand shows none. Restart a session
  started before the module was turned on.
- **Voice doesn't answer.** It needs Claude Code signed in (run `claude` once)
  and its speech models in `~/.local/share/aosvoice/`; `install.sh` downloads
  them (about 1 GB) and warns if it couldn't.
- **A sandboxed command fails** (module `sandbox`): writes outside the project
  and `/tmp` and network outside known hosts are blocked by design. Claude Code
  asks before retrying outside the sandbox.

## Companion app

| Problem | Try |
|---|---|
| The page doesn't load | Same network as the desktop? `aospad url` prints the current address; if it changed, reserve it in your router |
| It asks for a code again | The device was forgotten, or its browser cleared cookies: pair it again |
| Codes stop coming | After five wrong codes in a row, pairing pauses for an hour |
| A tab is missing | Its module is off, or the tab is off in `~/.config/aospad/config` |
| **Reconnecting** stays on screen | The desktop is asleep or off the network; it reconnects by itself |

## Gaming

See the troubleshooting section of [Gaming](gaming.md) for GPU faults, the
anti-cheat boot and launcher settings. Suspend on NVIDIA is covered in
[Power](power.md).

## Get help

- Search [the issues](https://github.com/abzu-studio/agent-os/issues), open and
  closed.
- Open a [bug report](https://github.com/abzu-studio/agent-os/issues/new/choose)
  with what happened, how to reproduce it, and the output of `agent-os check`
  and `uname -r`, your GPU, your modules and the release you run.
- Security problems go privately, as described in the
  [security policy](https://github.com/abzu-studio/agent-os/blob/main/SECURITY.md).
