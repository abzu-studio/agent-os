# aostop

The Agent OS task manager: CPU, memory and GPU at a glance with their last
minute as LED columns (a retro htop/btop look in liquid glass, monospace), and the processes, which you can sort and end.

![aostop preview](preview.png)

- **Open it** by going to the modules workspace (Super+Shift+M), where it
  tiles beside the mixer and Bluetooth like a dashboard; arriving there empty
  starts them all. Any other workspace works too: it fills whatever tile it gets.
- **Sort** by clicking name, cpu%, mem or vram; a glass marker
  glides to the column.
- **Select** a row (click, Up/Down, Page Up/Down) and **kill** it with its
  button or Delete (SIGTERM). A process that ignores it shows **kill -9**. Scroll for more rows. Esc closes.
- CPU shows a bar per thread and the package temperature where coretemp,
  k10temp or zenpower report it. GPU is detected: NVIDIA through NVML (with
  VRAM per process), AMD through amdgpu's sysfs; other GPUs leave the card out.
- Colours follow the active theme, reread whenever it is shown again.

## How it works

One process, single-threaded, blocking in poll(2) on the Wayland socket. It
reads /proc (and the GPU) once a second, and only while it is on screen:
every redraw asks for a frame callback, and Hyprland sends none to a window
on a workspace that is not shown, so away from it it sleeps with no timer and no CPU at all.
The same callbacks pace the markers' springs.

Drawn on the CPU into one reused shared-memory buffer (same stack as aosblue,
no toolkit, no GPU): the glass background is computed one row at a time, the
markers and buttons are the liquid-glass kit's lens (`aosglass`). NVML is
`dlopen`ed from the driver's `libnvidia-ml.so.1`, so nothing links against a
vendor library and the binary runs on any machine.

`aostop --preview out.ppm` renders this machine's numbers to an image.
