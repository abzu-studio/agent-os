# Power

The `power` module adds power profiles and sleep when idle. Turn it on in
Settings (**Super+I**, Modules) or in your host file:

```sh
MODULES=(power)
```

Nothing runs in the background: a profile is a few writes to `/sys`, made by
`scripts/power` when you change it, at login, and when a game exits.

## Power profiles

| Profile | ACPI platform profile | CPU energy preference |
|---|---|---|
| Power saver | `low-power` (or `quiet`, `cool`) | `power` |
| Balanced (default) | `balanced` | `balance_performance` |
| Performance | `performance` | `performance` |

The platform profile is the firmware's own fan curve and power limits; the
energy preference tells the CPU (`intel_pstate` or `amd-pstate`) how eagerly
to raise its clock. A machine without one of them skips it.
`etc/tmpfiles.d/power.conf` lets admins (`wheel`) write both, as
power-profiles-daemon lets the active user, without the daemon.

Change the profile in Settings (Power), with a click on the bar's gauge (it
cycles saver, balanced, performance; accent at performance), or in the
companion app's Settings tab. From a terminal:

```sh
scripts/power set performance   # power-saver | balanced | performance
scripts/power                   # the saved profile and idle minutes
```

With the `gaming` module, a game holds Performance while it runs (auto game
mode) and the saved profile comes back when it exits.

## Sleep when idle

After 5 minutes idle the screen locks, and the screens turn off 30 seconds
later. With this module the machine then sleeps (suspend to RAM) after the
idle time you pick: never, 15 minutes, 30 minutes (default) or an hour.
Nothing sleeps while a video plays, a game runs or a window is fullscreen:
apps that play media inhibit idle, and so does every fullscreen window.

The lock screen comes up before the machine sleeps, so it is locked when it
wakes. **Sleep now** is in Settings, the companion app and the command
palette (**Super+K**, Suspend).

Hibernation is not offered: Agent OS swaps to compressed RAM (zram), and
hibernation needs swap on disk.

## NVIDIA

Sleep needs the driver to save the GPU's memory first. Current NVIDIA drivers
do this from the kernel's own suspend path (`UseKernelSuspendNotifiers: 1`), so
the older `nvidia-suspend`/`nvidia-resume` services stay off and no module
option is needed. Check with:

```sh
grep -E 'PreserveVideoMemory|UseKernelSuspendNotifiers' /proc/driver/nvidia/params
```

## Undo

Turn the module off in Settings and run the installer; the gauge and the
Settings section go away, and the firmware's defaults come back at the next
boot. `~/.config/agent-os/power` holds your choice and can be deleted.
