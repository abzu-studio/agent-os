# aostop

The Agent OS task manager: graphs first. One graph per resource (CPU, memory,
GPU, power), each its own kind, filling the tile in a grid that follows its
shape. Click a graph and it opens into the processes, from most to least of
that resource. A retro htop/btop look in the Instrument design, monospace.

![aostop preview](preview.png)

- **Open it** on the modules workspace (Super+`), where it tiles beside the
  mixer and Bluetooth; any other workspace works too.
- **Graphs:** CPU as LED columns (plus an LED column per thread, temperature,
  load), memory as a waffle of 100 squares (one per percent), GPU as a smooth
  area (temperature, watts, VRAM), power as thin bars. NVIDIA through NVML,
  AMD through amdgpu's sysfs; other GPUs leave the GPU graph out.
- **Power** is one total of every sensor: RAPL (platform, else CPU packages and
  DRAM) plus the graphics card; board, drives and fans have none. The kernel
  keeps RAPL root-only (Platypus side channel), so `70-rapl.rules` gives it to
  group `power` and install.sh makes aostop setgid `power` (the `group` file);
  aostop opens the counters at start and drops the group at once.
- **Agents:** CPU, memory and GPU each carry a second series in the theme's
  yellow, with its own number beside the total: what AI agents use, counting
  each agent's whole process tree (its tools, shells, language servers, MCP
  servers). Any agent in the shared registry (`dotfiles/agents.txt`, plus
  `~/.config/agent-os/agents.txt`): Claude Code, Codex, Gemini, Antigravity or
  your own. Their processes are named in yellow in the lists. GPU share from
  NVML's per-process utilisation, or DRM fdinfo engine time on AMD (read for
  agent processes only).
- **Click a graph** (not power) for its processes: CPU share, resident memory
  or VRAM, each with a ten-cell meter. Click the graph again, or Esc, to go back.
- **Select** a row (click, Up/Down, Page Up/Down) and **kill** it with its
  button or Delete (SIGTERM). A process that ignores it shows **kill -9**.
- Type scales with the tile (1.25x to 1.6x), readable narrow or full-width.
- Colours follow the active theme, reread whenever it is shown again.

## How it works

One process, single-threaded, blocking in poll(2) on the Wayland socket. It
reads /proc (and the GPU) once a second, and only while it is on screen:
every redraw asks for a frame callback, and Hyprland sends none to a window
on a workspace that is not shown, so away from it it sleeps with no timer and no CPU at all.
The same callbacks pace the markers' springs.

Drawn on the CPU into one reused shared-memory buffer (same stack as aosblue,
no toolkit, no GPU) with the Instrument kit (`aoskit`): flat ink, corner
ticks, an accent wash for the selection, flat buttons. NVML is
`dlopen`ed from the driver's `libnvidia-ml.so.1`, so nothing links against a
vendor library and the binary runs on any machine.

`aostop --preview out.ppm` renders a demo machine to an image
(`AOSTOP_SIZE=WxH` for another tile shape). `aostop --feed` prints this
machine's numbers as one JSON line a second, for the companion app's task tab
(aospad runs it only while that tab is open).

## macOS

![aostop on macOS: CPU and memory graphs, the agents pane and the processes, with liquid glass controls](macos/screenshot.jpg)

The same task manager as a macOS app (macOS 26, Apple silicon or Intel), drawn
with the [Liquid Glass UI](https://liquidglass.onemorethink.dev) kit: CPU and
memory with the agents' share traced in blue beside the total, an agents
card, and the processes by CPU or memory, agents only if you like, with End
and Force quit. Its page ([`macos/App.tsx`](macos/App.tsx)) runs in the
system's WebKit over this same binary: the app runs its bundled
`aostop --feed` only while its window is on screen, so hidden or minimised it
costs nothing. On macOS the numbers come from Mach, libproc and sysctl
([`src/sys/macos.rs`](src/sys/macos.rs)); without root, libproc shows only your
own processes (your agents among them), while the totals are the whole
machine's. Temperature, power and the GPU need root on macOS and are left out. Its accent colour follows your Mac's (System Settings, Appearance), or pick one in View > Accent; every Agent OS app shares the pick.
