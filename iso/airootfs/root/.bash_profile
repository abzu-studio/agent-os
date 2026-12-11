# The installer starts on the first console; others are plain root shells.
[[ $(tty) == /dev/tty1 ]] && agent-os-installer
