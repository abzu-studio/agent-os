# Shared helpers. Sourced, not executed.
# shellcheck shell=bash
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOTFILES="$REPO/dotfiles"
PACKAGES="$REPO/packages"
AOS=~/.config/agent-os    # per-user state: theme, host, repo link, hypr-layers

# Layers on top of the distro base: detected hardware, then the modules the host opts into.
# The host (hosts/<name>/host.conf) is picked once with AOS_HOST=<name> ./install.sh.
HOST=${AOS_HOST:-$(cat "$AOS/host" 2>/dev/null || true)}
MODULES=(welcome claude)  # no host: the distro defaults; a host.conf sets its own list
if [[ -n $HOST ]]; then
    [[ -f $REPO/hosts/$HOST/host.conf ]] || { echo "no hosts/$HOST/host.conf" >&2; exit 1; }
    # shellcheck source=/dev/null
    source "$REPO/hosts/$HOST/host.conf"
    # A module renamed since the file was written is on under its new id (dotfiles/renamed.txt).
    mapfile -t MODULES < <(printf '%s\n' "${MODULES[@]}" |
        awk 'NR == FNR {if ($1 == "module") r[$2] = $3; next} NF {print ($1 in r) ? r[$1] : $1}' "$DOTFILES/renamed.txt" -)
fi
# Detected hardware layers (GPU driver, CPU microcode, laptop) come from scripts/hardware.
LAYERS=" $("$REPO/scripts/hardware" | xargs) ${MODULES[*]} "
on() { [[ $LAYERS == *" $1 "* ]]; }
# Is a Windows game (Proton/Wine) running? Nothing heavy should start then.
game() { pgrep -f '\.exe( |$)' >/dev/null; }

if [[ -t 1 ]]; then c_ok=$'\e[32m' c_warn=$'\e[33m' c_err=$'\e[31m' c_off=$'\e[0m'; fi
ok()   { printf '%s ok%s   %s\n' "${c_ok-}" "${c_off-}" "$*"; }
warn() { printf '%s warn%s %s\n' "${c_warn-}" "${c_off-}" "$*" >&2; }
die()  { printf '%s err%s  %s\n' "${c_err-}" "${c_off-}" "$*" >&2; exit 1; }

# Package names from packages/<list>.txt, without comments or blank lines.
list() { sed 's/#.*//' "$PACKAGES/$1.txt" | awk 'NF {print $1}'; }
# Lists of the active layers: packages/<layer>.txt, and packages/<a>+<b>.txt when both
# layers are on (gaming+gpu-amd: the 32-bit driver for that GPU, only with module gaming).
layerlists() {
    local f l n
    for f in "$PACKAGES"/*.txt; do
        n=${f##*/} n=${n%.txt}
        for l in ${n//+/ }; do on "$l" || continue 2; done
        echo "$n"
    done
}
# Packages of the active layers (from any repo or the AUR).
layerpkgs() { local l; for l in $(layerlists); do list "$l"; done; }
# AUR packages, "name commit": a list line with a second column is built from that
# reviewed commit of its AUR repository (scripts/aur bumps it). Those of the active
# layers, or with "all" every list's.
pins() {
    local l ls=("$PACKAGES"/{pacman,cachyos}.txt)
    if [[ ${1-} == all ]]; then ls=("$PACKAGES"/*.txt)
    else for l in $(layerlists); do ls+=("$PACKAGES/$l.txt"); done; fi
    sed 's/#.*//' "${ls[@]}" | awk 'NF == 2'
}
AUR=~/.cache/agent-os/aur  # clones of the pinned AUR repositories
# The version an AUR package has at a commit, fetching its repository as needed.
aurver() {  # name commit
    local d=$AUR/$1
    [[ -d $d ]] || git clone -q --no-checkout "https://aur.archlinux.org/$1.git" "$d" || return
    git -C "$d" cat-file -e "$2^{commit}" 2>/dev/null || git -C "$d" fetch -q origin || return
    git -C "$d" show "$2:.SRCINFO" | awk -F' = ' '$1 == "\tepoch" {e = $2 ":"} $1 == "\tpkgver" {v = $2}
        $1 == "\tpkgrel" {r = $2} END {if (v) print e v "-" r; else exit 1}'
}

# Manifest entries as "kind src dst", with ~ expanded: the base and the active layers,
# or with "off" those of the layers that are off.
manifest() {
    local kind rel dst layer
    while read -r kind rel dst layer; do
        [[ -z $kind || $kind == \#* ]] && continue
        if [[ ${1-} == off ]]; then [[ -n $layer ]] && ! on "$layer" || continue
        else [[ -z $layer ]] || on "$layer" || continue; fi
        printf '%s %s %s\n' "$kind" "$DOTFILES/$rel" "${dst/#\~/$HOME}"
    done < "$DOTFILES/manifest.txt"
}

# Lua files Hyprland loads after its own config: each active layer's, then the host's.
hyprlayers() { local s; for s in $(printf "$DOTFILES/hypr/%s.lua " $LAYERS) "$REPO/hosts/$HOST/hypr.lua"; do [[ ! -f $s ]] || echo "$s"; done; }
# Crates install.sh builds: those without a "layer" file, or whose layer is on.
crates() { local c; for c in "$REPO"/tools/crates/*/; do [[ ! -f $c/layer ]] || on "$(<"$c/layer")" && echo "${c%/}"; done; }

# Is a target still the one the repo put there? (a link to it, or an unchanged copy;
# a file the user changed is theirs and stays). A copy only root can read, such as
# one in /etc/polkit-1/rules.d, is compared as root.
ours() {
    if [[ $1 == link ]]; then [[ $(readlink -- "$3") == "$2" ]]
    else cmp -s -- "$2" "$3" || sudo -n cmp -s -- "$2" "$3" 2>/dev/null; fi
}

# Ask before a step.
confirm() { read -rp "$* [y/N] " a; [[ $a == [yY] ]]; }

# Unit lines from dotfiles/units.txt as "scope state unit", those of layers that are off left out.
unitlist() {
    local a b c l
    while read -r a b c l; do
        [[ -z $l ]] || { [[ $l == !* ]] && ! on "${l#!}"; } || { [[ $l != !* ]] && on "$l"; } || continue
        echo "$a $b $c"
    done < <(sed -e 's/#.*//' -e '/^[[:space:]]*$/d' "$DOTFILES/units.txt")
}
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
# pacman hooks (00- and zzzz-agent-os-boot-mount.hook) mount it plainly for the length of
# a transaction: kernel and boot loader hooks refuse a /boot on an automount point.
ESP_OPTS=noauto,x-systemd.automount,x-systemd.idle-timeout=1min
# Is /boot either not a separate vfat mount or already on demand?
esp_ok() { awk '$1 !~ /^#/ && $2 == "/boot" && $3 == "vfat" && $4 !~ /x-systemd.automount/ {bad=1} END {exit bad}' /etc/fstab; }
# Limine run by limine-entry-tool (package limine-mkinitcpio-hook, scripts/secureboot and
# scripts/snapshots): it writes /boot/limine.conf from /etc/kernel/cmdline and
# /etc/default/limine and adds a "Limine" firmware entry last in the boot order.
# limine_prep sets those two files up before the package goes in; the limine.conf
# found first is kept as /root/limine.conf.orig.
limine_prep() {
    sudo install -d /etc/kernel
    sed -E 's/(^| )(BOOT_IMAGE|initrd)=[^ ]*//g; s/^ +//' /proc/cmdline | sudo tee /etc/kernel/cmdline >/dev/null
    printf 'ESP_PATH=/boot\nENABLE_UKI=no\nUEFI_BOOT_ORDER=last\n' | sudo tee /etc/default/limine >/dev/null
    sudo find /boot -name limine.conf -exec cp -n {} /root/limine.conf.orig \; -quit
    sudo test -f /boot/limine.conf || echo 'timeout: 5' | sudo tee /boot/limine.conf >/dev/null
}
# KEY=value in /etc/default/limine, replacing an earlier value; false if it was already so.
limine_set() {
    sudo grep -qx "$1=$2" /etc/default/limine && return 1
    sudo sed -i "/^$1=/d" /etc/default/limine
    echo "$1=$2" | sudo tee -a /etc/default/limine >/dev/null
}
# A UEFI global variable's value (SecureBoot, SetupMode: 1 or 0).
efi() { od -An -t u1 "/sys/firmware/efi/efivars/$1-8be4df61-93ca-11d2-aa0d-00e098032b8c" 2>/dev/null | awk '{print $NF}'; }
# A firmware boot entry's number, by its label.
efientry() { efibootmgr | sed -n "s/^Boot\([0-9A-F]\{4\}\)\* $1\t.*/\1/p"; }
# A step only the user can do (BIOS, reboot): say it, and that the script resumes after.
next() { printf '\nNext: %s\nThen run scripts/%s again.\n' "$*" "${0##*/}"; exit 0; }
# Boot through the "Limine" entry once (a failed boot falls back on the next restart),
# then make it first in the boot order, the stock kernel preselected.
limine_first() {
    local lim order h
    lim=$(efientry Limine)
    [[ -n $lim ]] || die "no \"Limine\" firmware entry; run: sudo limine-update"
    order=$(efibootmgr | sed -n 's/^BootOrder: //p')
    [[ $order == "$lim"* ]] && return   # already first (the Agent OS installer puts it there)
    [[ $(efibootmgr | sed -n 's/^BootCurrent: //p') == "$lim" ]] ||
        next "test the new entry once: sudo efibootmgr --bootnext $lim && reboot (a failed boot recovers on the next restart)"
    echo "Make Limine ($lim) first in the boot order (now $order), stock kernel preselected."
    confirm "Continue?" || exit 1
    sudo grep -q '^default_entry:' /boot/limine.conf || sudo sed -i '1i default_entry: Arch Linux/linux' /boot/limine.conf
    # A hook that copies Limine to EFI/BOOT only refreshes the old, now unused loader.
    h=/etc/pacman.d/hooks/99-limine.hook; [[ -f $h ]] && sudo mv "$h" "$h.disabled"
    sudo efibootmgr --bootorder "$lim$(sed "s/\(^\|,\)$lim//; s/^,*/,/; s/,$//" <<< "$order")" >/dev/null
}

# What the "nopasswd" module puts in /etc/sudoers.d/10-agent-os (empty when off).
sudoers() { on nopasswd && echo "$USER ALL=(ALL) NOPASSWD: ALL" || true; }
