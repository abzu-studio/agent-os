# Shared helpers. Sourced, not executed.
# shellcheck shell=bash
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOTFILES="$REPO/dotfiles"
PACKAGES="$REPO/packages"
AOS=~/.config/agent-os    # per-user state: theme, host, repo link, hypr-layers

# Layers on top of the distro base: detected hardware, then the modules the host opts into.
# The host (hosts/<name>/host.conf) is picked once with AOS_HOST=<name> ./install.sh.
HOST=${AOS_HOST:-$(cat "$AOS/host" 2>/dev/null || true)}
MODULES=()                # host.conf sets it; no host = distro defaults only
if [[ -n $HOST ]]; then
    [[ -f $REPO/hosts/$HOST/host.conf ]] || { echo "no hosts/$HOST/host.conf" >&2; exit 1; }
    # shellcheck source=/dev/null
    source "$REPO/hosts/$HOST/host.conf"
fi
hardware() {
    local c
    for c in /sys/bus/pci/devices/*/class; do
        [[ $(<"$c") == 0x03* ]] || continue   # display controllers
        case $(<"${c%class}vendor") in 0x10de) echo gpu-nvidia ;; 0x1002) echo gpu-amd ;; 0x8086) echo gpu-intel ;; esac
    done | sort -u
    grep -qm1 GenuineIntel /proc/cpuinfo && echo cpu-intel || echo cpu-amd
    ! compgen -G '/sys/class/backlight/*' >/dev/null || echo backlight
}
LAYERS=" $(hardware | xargs) ${MODULES[*]} "
on() { [[ $LAYERS == *" $1 "* ]]; }
# Is a Windows game (Proton/Wine) running? Nothing heavy should start then.
game() { pgrep -f '\.exe( |$)' >/dev/null; }

if [[ -t 1 ]]; then c_ok=$'\e[32m' c_warn=$'\e[33m' c_err=$'\e[31m' c_off=$'\e[0m'; fi
ok()   { printf '%s ok%s   %s\n' "${c_ok-}" "${c_off-}" "$*"; }
warn() { printf '%s warn%s %s\n' "${c_warn-}" "${c_off-}" "$*" >&2; }
die()  { printf '%s err%s  %s\n' "${c_err-}" "${c_off-}" "$*" >&2; exit 1; }

# Package names from packages/<list>.txt, without comments or blank lines.
list() { sed -e 's/#.*//' -e 's/[[:space:]]*$//' -e '/^$/d' "$PACKAGES/$1.txt"; }
# Packages of the active layers (packages/<layer>.txt, from any repo or the AUR).
layerpkgs() { local l; for l in $LAYERS; do [[ ! -f $PACKAGES/$l.txt ]] || list "$l"; done; }

# Manifest entries of the base and the active layers as "kind src dst", with ~ expanded.
manifest() {
    local kind rel dst layer
    while read -r kind rel dst layer; do
        [[ -z $kind || $kind == \#* ]] && continue
        [[ -z $layer ]] || on "$layer" || continue
        printf '%s %s %s\n' "$kind" "$DOTFILES/$rel" "${dst/#\~/$HOME}"
    done < "$DOTFILES/manifest.txt"
}

# Ask before a step.
confirm() { read -rp "$* [y/N] " a; [[ $a == [yY] ]]; }

# Unit lines from dotfiles/units.txt as "scope state unit".
unitlist() { sed -e 's/#.*//' -e '/^[[:space:]]*$/d' "$DOTFILES/units.txt"; }
# systemctl scope flag for a units.txt scope.
uflag() { case $1 in global) echo --global ;; user) echo --user ;; esac; }
# Is the unit installed? (an instance like ly@tty1.service counts if its template is)
uexists() { local t=$2; [[ $t == *@?*.* ]] && t=${t%%@*}@.${t##*.}
    [[ -n $(systemctl $1 list-unit-files --no-legend -- "$t" 2>/dev/null) ]]; }
# Does a dbus-state unit have its D-Bus alias and no boot (wants) link? Prints the alias.
ualias() { sed -n 's/^Alias=//p' "$(systemctl show -P FragmentPath -- "$1")"; }
dbus_only() {
    local a; a=$(ualias "$1")
    [[ -n $a && -L /etc/systemd/system/$a && -z $(find /etc/systemd/system -path '*.wants/*' -name "$1") ]]
}

# /boot (a vfat EFI system partition) mounted on first use, not at boot: the mount took
# ~0.8 s and held back /home and every later local mount. Kernel updates and bootloader
# tools still reach it (the automount mounts it), and it unmounts after a quiet minute.
ESP_OPTS=noauto,x-systemd.automount,x-systemd.idle-timeout=1min
# Is /boot either not a separate vfat mount or already on demand?
esp_ok() { awk '$1 !~ /^#/ && $2 == "/boot" && $3 == "vfat" && $4 !~ /x-systemd.automount/ {bad=1} END {exit bad}' /etc/fstab; }

# What the "nopasswd" module puts in /etc/sudoers.d/10-agent-os (empty when off).
sudoers() { on nopasswd && echo "$USER ALL=(ALL) NOPASSWD: ALL" || true; }
