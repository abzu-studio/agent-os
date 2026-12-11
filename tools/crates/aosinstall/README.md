# aosinstall

The Agent OS installer: the full-screen app on the installer image
([docs/installer.md](../../../docs/installer.md)). Welcome and the hardware it
found, network, language and keyboard and time zone, disk, account, modules,
review, then the install with live progress.

It only collects answers: `scripts/install-os` does the install, and reports
progress as `@<percent> <what>` lines that this app turns into the progress
screen. The password goes to it as a SHA-512 crypt hash.

- Runs in [cage](https://github.com/cage-kiosk/cage) as root on the image;
  `agent-os-installer` (iso/) starts it on the first console.
- Software-rendered with `aoskit` (Instrument) like every panel; redraws only while
  something moves, and at a few frames a second during the install (the
  build needs the CPU).
- Its `layer` file is `iso`, a layer no machine turns on: `install.sh` never
  builds it; `scripts/iso` builds it for any x86-64 CPU.

```sh
aosinstall --preview disk disk.ppm 2560x1600   # any screen, without a display
```
