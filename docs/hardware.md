# Hardware

Agent OS detects the machine instead of asking about it. `scripts/hardware`
reads `/sys` and `/proc` (nothing else, so it runs the same on a live ISO, in
a chroot and on an installed system) and prints the hardware layers. Each layer
brings its packages (`packages/<layer>.txt`, and `packages/<a>+<b>.txt` when both layers are on, such as `gaming+gpu-amd`: Steam's 32-bit driver for that GPU), its Hyprland settings
(`dotfiles/hypr/<layer>.lua`) and any manifest lines tagged with it. Nothing
for hardware you don't have is installed.

```sh
scripts/hardware             # the layers: gpu-nvidia-open gpu-nvidia cpu-intel
scripts/hardware --about     # with what was found, as Dial > Modules shows it
scripts/hardware --packages  # the packages, for an installer that adds drivers up front
```

## Layers

| Layer | Found by | Brings |
|---|---|---|
| `gpu-nvidia-open` | NVIDIA, Turing or newer (RTX 20 and later, GTX 16): PCI device id 0x1e00 and up | `nvidia-open`, the open kernel modules built for the stock kernel |
| `gpu-nvidia-legacy` | NVIDIA Maxwell, Pascal or Volta (GTX 750 to GTX 10, Titan V): 0x1340 to 0x1dff | `nvidia-580xx-dkms` (AUR) and `linux-headers`: driver 580, the last for these cards; Arch's own driver dropped them at 590. Its utilities need 32-bit libraries, so `install.sh` turns on Arch's `[multilib]` repo |
| `gpu-nvidia` | either of the two above | `libva-nvidia-driver`; when NVIDIA drives the screens, `LIBVA_DRIVER_NAME` and `__GLX_VENDOR_LIBRARY_NAME`; game settings ([gaming](gaming.md)) |
| `gpu-nouveau` | NVIDIA Kepler and older | `vulkan-nouveau`; no NVIDIA driver supports them anymore |
| `gpu-hybrid` | NVIDIA beside an Intel or AMD GPU (most gaming laptops) | `nvidia-prime`. The integrated GPU drives the screens and decodes video; `prime-run <app>` (or `prime-run %command%` in Steam) runs one app on NVIDIA, which otherwise sleeps |
| `gpu-amd` | an AMD GPU | `vulkan-radeon` (Mesa's GL and VA-API come with Hyprland) |
| `gpu-intel` | an Intel GPU | `vulkan-intel`, `intel-media-driver` |
| `gpu-virtual` | only a virtual machine's display adapter (virtio, QEMU, VMware, VirtualBox) | nothing of its own; with module `gaming`, Mesa's software Vulkan for Steam |
| `cpu-intel`, `cpu-amd` | the CPU vendor | microcode, loaded early by mkinitcpio's `microcode` hook |
| `laptop` | a battery that powers the machine (a mouse's or a phone's doesn't count) | lid handling when docked |

With two NVIDIA generations in one machine, the older one decides: driver 580
also runs Turing and newer, the open modules don't run Pascal.

Not a layer, because every machine gets it and it costs nothing where the
hardware is missing:

- **Screens.** Each one runs at its native resolution and its fastest refresh
  rate ("preferred" is often 60 Hz, or 100 Hz on some 165 Hz monitors), at an
  automatic scale, new ones to the right. A screen set in Dial > Display
  keeps what was chosen there (`hosts/<name>/hypr.lua`).
- **Battery.** The top bar shows the charge on a laptop (the accent while
  charging, yellow when low), as does the companion app's desktop tab. It reads
  `/sys/class/power_supply` once a minute and wakes on the kernel's power events
  for a charger plugged in or out. Nothing runs for it on a desktop.
- **Brightness.** The brightness keys and Dial > Display drive a laptop
  panel through logind and external monitors over DDC/CI.
- **Touchpad.** Tap to click and three-finger swipes between workspaces.

## Laptops

Close the lid with another screen on and the built-in panel turns off, its
workspaces moving to the other screens; open it and the panel comes back.
Without another screen, logind suspends as usual. This also holds when the
machine starts with the lid closed.

Power profiles and sleep when idle are the `power` module ([power](power.md)).

## Kernels and NVIDIA

`nvidia-open` is built for the stock `linux` kernel, which every install has.
Another kernel needs its own module: its `<kernel>-nvidia-open` package where
the kernel's repo has one (CachyOS kernels do), `nvidia-lts-open` for
`linux-lts`, or `nvidia-open-dkms` with the kernel's headers. `install.sh` names
any installed kernel that has no NVIDIA module. Driver 580 (`gpu-nvidia-legacy`)
builds with DKMS, so each kernel needs its headers.

### Why no early KMS for NVIDIA

Intel and AMD get kernel mode setting from the initramfs through mkinitcpio's
default `kms` hook. NVIDIA's driver turns mode setting and its framebuffer on
by itself (the defaults since 560 and 570), so the display works from the
first frame of the login screen without it. Adding the NVIDIA modules to the
initramfs would add the GPU firmware, about 100 MB, to every boot and every
kernel update, for nothing visible. Agent OS leaves `/etc/mkinitcpio.conf`
alone.

## Adding hardware

Add detection to `scripts/hardware` (a line in its header, a `printf` of the
layer), a case to `tests/hardware` (it fakes `/sys` and `/proc`; CI runs it),
and the layer's files. A layer is known to CI's checks once `scripts/hardware`
prints it.

## Changing hardware

Swap a GPU or move the disk to another machine, then run `./install.sh`: the
new layers' packages and settings go in, and Dial > Modules says when that
is still to do.
