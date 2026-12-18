#!/usr/bin/env bash
# Turn a fresh Arch install into Agent OS. Idempotent: re-run any time.
#
#   install.sh                     packages, links, tools, units (everything but boot)
#   install.sh packages|links|tools|units   one step
#   AOS_HOST=<name> install.sh     also apply hosts/<name>/ (remembered for later runs)
#
# Installs the distro base plus the layers for this machine: detected GPU/CPU and the
# modules hosts/<name>/host.conf opts into. Boot changes are separate scripts, run
# afterwards: scripts/snapshots (snapshots and boot rollback, / on btrfs) and
# scripts/secureboot (Secure Boot and the anti-cheat kernel, module "gaming").
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/scripts/lib.sh"
(( EUID )) || die "run as your user, not root (sudo is called when needed)"
[[ -f /etc/arch-release ]] || die "Agent OS installs on top of Arch Linux"
mkdir -p "$AOS"
# One run at a time: two at once race on the same files and start the desktop twice.
exec 9>"${XDG_RUNTIME_DIR:-/tmp}/agent-os-install.lock"
flock -n 9 || { warn "another install.sh is running, waiting for it"; flock 9; }
[[ -z $HOST ]] || echo "$HOST" > "$AOS/host"
ok "layers:$LAYERS(host ${HOST:-none})"
# With scripts/snapshots set up: a snapshot to boot back to if this run breaks something.
! command -v snapper >/dev/null || sudo snapper -c root create -c number -d "install.sh $*" 2>/dev/null || true

# Names that changed (dotfiles/renamed.txt): move an install made under the old ones.
# Each step looks for something of the old name first, so a moved install costs nothing.
# What ran under an old name starts again under the new one at the end of the run,
# even while a game runs (relaunch).
RELAUNCH=() RESTART=()
renamed() {
    local kind o n x d u m=
    while read -r kind o n x <&3; do
        if [[ $kind == module ]]; then
            sed -i -E "/^MODULES=/ s/([( ])$o([ )])/\1$n\2/" "$REPO"/hosts/*/host.conf 2>/dev/null || true
            [[ ! -f $AOS/layers ]] || sed -i -E "s/(^| )$o( |$)/\1$n\2/" "$AOS/layers"
            continue
        fi
        [[ $kind == tool ]] || continue
        # A folder left under the old name (say, a tool's scratch files) breaks the workspace.
        [[ ! -d $REPO/tools/crates/$o || -e $REPO/tools/crates/$o/Cargo.toml ]] || rm -rf -- "$REPO/tools/crates/$o"
        for u in ~/.config/systemd/user/"$o".* ~/.config/systemd/user/"$o"-*.*; do
            [[ -L $u || -e $u ]] || continue
            u=${u##*/}
            [[ $u != *.service ]] || ! systemctl --user is-active -q -- "$u" || RESTART+=("$n${u#"$o"}")
            systemctl --user stop -- "$u" 2>/dev/null || true
            find ~/.config/systemd/user -name "$u" -delete && m=1 && ok "removed $u"
        done
        # Its programs, and a watcher that runs it per event (wl-paste --watch).
        while read -r d u; do
            RELAUNCH+=("${u/$o/$n}"); kill -- "$d" && ok "stopped $o"
        done < <(pgrep -au "$USER" -f -- "^([^ ]*/)?$o( |$)|--watch [^ ]*/$o( |$)")
        if [[ -e ~/.local/bin/$o ]]; then
            [[ $x != keyring ]] || ! command -v secret-tool >/dev/null || rekey "$o" "$n"
        fi
        for d in ~/.config ~/.local/share ~/.local/state ~/.cache; do
            if [[ -L $d/$o ]]; then rm -- "$d/$o"
            elif [[ -d $d/$o && ! -e $d/$n ]]; then mv -- "$d/$o" "$d/$n" && ok "moved $d/$o to $n"
            fi
        done
        rm -rf -- ~/.local/share/kio/servicemenus/"$o".desktop "${XDG_RUNTIME_DIR:-/nonexistent}/$o"*
        for d in /etc/polkit-1/rules.d/*-"$o".rules; do [[ ! -e $d ]] || sudo rm -- "$d"; done
        [[ ! -f $AOS/session ]] || sed -i "s/\b$o\b/$n/g" "$AOS/session"
    done 3<"$DOTFILES/renamed.txt"
    [[ -z $m ]] || systemctl --user daemon-reload
}
# After the run: start what renamed() stopped, under its new name, unless it runs already.
relaunch() {
    local c
    if (( ${#RESTART[@]} )); then systemctl --user start -- "${RESTART[@]}" && ok "started ${RESTART[*]}"; fi
    [[ -n ${HYPRLAND_INSTANCE_SIGNATURE-} ]] || return 0
    for c in "${RELAUNCH[@]}"; do
        pgrep -u "$USER" -fx -- "$c" >/dev/null && continue
        hyprctl -q dispatch "hl.dsp.exec_cmd(\"$c\")" && ok "started $c"
    done
}
# Each keyring item of service $1, stored again under service $2, then the old one cleared.
# secret-tool prints an item's attributes on stderr and the rest on stdout: unbuffered,
# so they come in order, each item opening with its "[path]" line.
rekey() {
    local l k v a=() s=
    put() { [[ -z $s ]] || { printf %s "$s" | secret-tool store --label="$2" service "$2" "${a[@]}" && secret-tool clear service "$1" "${a[@]}"; }; a=() s=; }
    while IFS= read -r l; do
        if [[ $l == '['* ]]; then put "$1" "$2"
        elif [[ $l == attribute.* ]]; then k=${l#attribute.} v=${k#* = } k=${k%% = *}; [[ $k == service ]] || a+=("$k" "$v")
        elif [[ $l == 'secret = '* ]]; then s=${l#secret = }
        fi
    done < <(stdbuf -o0 secret-tool search --all --unlock service "$1" 2>&1)
    put "$1" "$2"
    [[ -z $(secret-tool search service "$2" 2>/dev/null) ]] || ok "keyring: $1 is $2"
}

packages() {
    # Module "nopasswd": sudo without a password, for unattended agents. Off by default.
    local t; t=$(mktemp); sudoers > "$t"
    if [[ -s $t ]] && ! sudo cmp -s "$t" /etc/sudoers.d/10-agent-os; then
        sudo visudo -cqf "$t" && sudo install -m440 "$t" /etc/sudoers.d/10-agent-os
    elif [[ ! -s $t ]] && sudo test -e /etc/sudoers.d/10-agent-os; then
        sudo rm /etc/sudoers.d/10-agent-os   # the module was turned off
    fi
    rm -f "$t"
    # [cachyos] goes last so Arch wins for every package both carry (docs/gaming.md).
    if ! grep -qx '\[cachyos\]' /etc/pacman.conf; then
        sudo pacman-key --recv-keys F3B607488DB35A47 --keyserver keyserver.ubuntu.com
        sudo pacman-key --lsign-key F3B607488DB35A47
        printf '\n[cachyos]\nServer = https://mirror.cachyos.org/repo/x86_64/cachyos\n' | sudo tee -a /etc/pacman.conf >/dev/null
    fi
    # Steam (module gaming) and NVIDIA driver 580 (gpu-nvidia-legacy) need 32-bit libraries:
    # Arch's [multilib], commented out in the stock pacman.conf. Undo: comment it out again.
    if { on gaming || on gpu-nvidia-legacy; } && ! grep -qx '\[multilib\]' /etc/pacman.conf; then
        sudo sed -i '/^#\[multilib\]$/,/^#Include/ s/^#//' /etc/pacman.conf
    fi
    sudo pacman -Syu --needed --noconfirm $(list pacman) $(list cachyos)
    # A Rust toolchain before the AUR: Rust packages (owly) and the tools step build with it.
    rustup default stable >/dev/null

    # 1Password's signing key, from https://support.1password.com/install-linux/
    on 1password && ! gpg -k 3FEF9748469ADBE15DA7CA80AC2D62742012EA22 &>/dev/null &&
        curl -fsS https://downloads.1password.com/linux/keys/1password.asc | gpg --import
    local p; p=$(comm -23 <(layerpkgs | sort -u) <(pins | cut -d' ' -f1 | sort))
    [[ -z $p ]] || sudo pacman -S --needed --noconfirm $p
    aur
    # Listed packages count as explicit, even ones the base install pulled in as a
    # dependency: drift compares against explicit packages, and nothing autoremoves them.
    sudo pacman -D -q --asexplicit $(list pacman) $(list cachyos) $(layerpkgs) >/dev/null
    # The NVIDIA driver is built per kernel: name any kernel left without it (docs/hardware.md).
    local m k
    on gpu-nvidia && for m in /usr/lib/modules/*/pkgbase; do
        [[ -z $(find "${m%/*}" -name 'nvidia.ko*' -print -quit) ]] || continue
        k=$(<"$m")
        if on gpu-nvidia-legacy; then warn "kernel $k has no NVIDIA driver: install $k-headers (DKMS builds it)"
        else warn "kernel $k has no NVIDIA driver: install its own NVIDIA module package, or nvidia-open-dkms and $k-headers"; fi
    done

    # /boot on demand (lib.sh ESP_OPTS). Undo: drop those options from /boot's fstab line.
    if ! esp_ok; then
        sudo sed -i -E "/^[^#]\S*\s+\/boot\s+vfat\s/ s/^(\S+\s+\S+\s+\S+\s+)(\S+)/\1\2,$ESP_OPTS/" /etc/fstab
        sudo systemctl daemon-reload   # takes effect at the next boot
    fi
    # Realtime audio: PipeWire raises its threads itself once the user may (realtime-privileges'
    # limits). Takes effect at the next login. Undo: sudo gpasswd -d "$USER" realtime.
    grep -qw realtime <<<"$(id -nG "$USER")" || sudo usermod -aG realtime "$USER"
    sudo timedatectl set-ntp true
    command -v gh >/dev/null && gh auth status &>/dev/null && gh auth setup-git
    ok "packages and services"
}

links() {
    local kind src dst s
    while read -r kind src dst; do
        [[ -e $src ]] || die "missing in repo: $src"
        if [[ $kind == link ]]; then
            [[ $(readlink -- "$dst") == "$src" ]] && { ok "$dst"; continue; }
            mkdir -p -- "${dst%/*}"
            # A real file or folder may hold the user's own edits: keep it aside. A stale
            # link (say, into an old copy of the repo) holds nothing: replace it in place.
            [[ -e $dst && ! -L $dst ]] && mv -- "$dst" "$dst.bak.$(date +%s)" && warn "backed up $dst"
            ln -sfn -- "$src" "$dst"
        else
            cmp -s -- "$src" "$dst" && { ok "$dst"; continue; }
            s=sudo; [[ $dst == "$HOME"/* ]] && s=
            $s install -Dm644 -- "$src" "$dst"
            # Permissions on /sys and the like: now, not only from the next boot.
            [[ $dst != /etc/tmpfiles.d/* ]] || sudo systemd-tmpfiles --create -- "$dst"
        fi
        ok "$dst"
    done < <(manifest)
    # A module switched off: remove what it put in place, stopping its user units first.
    while read -r kind src dst; do
        ours "$kind" "$src" "$dst" || continue
        [[ $dst != "$HOME"/.config/systemd/user/* ]] || systemctl --user disable --now -q -- "${dst##*/}" || true
        [[ $dst != /etc/systemd/system/* ]] || sudo systemctl disable -q -- "${dst##*/}" || true
        s=sudo; [[ $dst == "$HOME"/* ]] && s=
        $s rm -f -- "$dst" && ok "removed $dst"
    done < <(manifest off)
    # Module a11y switched off: its settings go, and GTK apps' come back to the defaults.
    on a11y || [[ ! -e $AOS/a11y ]] || "$REPO/scripts/a11y" reset
    # Hyprland's binds reach the scripts through this link, wherever the repo is cloned.
    ln -sfn -- "$REPO" "$AOS/repo"
    hyprlayers > "$AOS/hypr-layers"
    # Active theme is user state (scripts/theme switches it): only set the default once.
    # The default is the schedule's dark theme (themes/daynight.conf).
    [[ -L $AOS/theme ]] || "$REPO/scripts/theme" --no-reload "$(sed -n 's/^DARK_THEME=//p' "$REPO/themes/daynight.conf")"
    # Login screen colours follow the theme: a root-owned copy of scripts/ly-theme plus a
    # sudoers rule for it alone. Touches 5 colour keys in /etc/ly/config.ini; rollback and
    # removal are in the script's header.
    cmp -s "$REPO/scripts/ly-theme" /usr/local/bin/agent-os-ly-theme || sudo "$REPO/scripts/ly-theme" --install
}

# AUR packages, each built from the commit its list pins (docs/supply-chain.md): the
# PKGBUILD reviewed at that commit, with the source checksums it holds. The packages
# also go into pacman's cache, so "agent-os update rollback" can put them back.
aur() {
    local n c v f
    while read -r n c <&3; do   # fd 3: makepkg and pacman keep stdin
        v=$(aurver "$n" "$c") || die "$n: commit $c not found in its AUR repository"
        [[ $(pacman -Q "$n" 2>/dev/null) == "$n $v" ]] && continue
        git -C "$AUR/$n" -c advice.detachedHead=false checkout -qf "$c"
        (cd "$AUR/$n" && makepkg -sf --noconfirm --needed) || die "$n: build failed"
        mapfile -t f < <(cd "$AUR/$n" && makepkg --packagelist)
        sudo pacman -U --needed --noconfirm -- "${f[@]}"
        sudo install -m644 -t /var/cache/pacman/pkg -- "${f[@]}"
        git -C "$AUR/$n" clean -qfdx
        ok "$n $v"
    done 3< <(pins)
}

tools() {
    mkdir -p ~/.local/share/applications
    local c d n f
    for c in "$REPO"/tools/crates/*/; do
        # A crate with a "layer" file belongs to that module or hardware layer.
        [[ ! -f $c/layer ]] || on "$(<"$c/layer")" || continue
        # A library only (ink) is built into the crates that use it.
        [[ -f $c/src/main.rs ]] || continue
        # With the a11y module, the kit tools carry the screen reader's view (ink::reader).
        f=()
        ! on a11y || ! grep -q '^reader = ' "$c/Cargo.toml" || f=(--features reader)
        (cd "$REPO/tools" && cargo install -q --locked --path "$c" --root "$HOME/.local" --target-dir target "${f[@]}")
        n=$(basename "$c")
        # A "group" file: the binary runs setgid to it, root-owned so it can't be swapped
        # (gauge: group power reads the RAPL counters, see 70-rapl.rules).
        if [[ -f $c/group ]]; then
            d=$(<"$c/group")
            getent group "$d" >/dev/null || sudo groupadd -r "$d"
            # A fresh root-owned file from the build, never a chown of a path in a
            # user-writable folder (a link swapped in there would be followed).
            sudo install -o root -g "$d" -m 2755 -T -- "$REPO/tools/target/release/$n" ~/.local/bin/"$n"
        fi
        # A crate that is also a cdylib ships a LADSPA plugin (fader's engine).
        # Its engine (the $n service) keeps the plugin and graph it started with:
        # restart it when either is newer, unless a game is running.
        if grep -q cdylib "$c/Cargo.toml"; then
            (cd "$REPO/tools" && cargo build -q --release --locked --lib -p "$n")
            d=~/.local/lib/ladspa/$n.so
            cmp -s "$REPO/tools/target/release/lib$n.so" "$d" ||
                install -Dm755 "$REPO/tools/target/release/lib$n.so" "$d"
            d=$(systemctl --user show -P ActiveEnterTimestamp "$n" 2>/dev/null) || true
            if [[ -n $d ]] && (( $(stat -Lc %Y ~/.local/lib/ladspa/"$n".so ~/.config/pipewire/"$n".conf | sort -n | tail -1) > $(date -d "$d" +%s) )); then
                if game; then
                    warn "$n: a game is running; restart it later: systemctl --user restart $n"
                else
                    systemctl --user try-restart "$n" && ok "restarted $n"
                fi
            fi
        fi
        # A "fetch" file lists models the crate needs: "<file> <url> <sha256>", into
        # ~/.local/share/<crate>/. A download that doesn't match is thrown away.
        if [[ -f $c/fetch ]]; then
            while read -r d u h; do
                [[ -z $d || $d == \#* || -s ~/.local/share/$n/$d ]] && continue
                d=~/.local/share/$n/$d
                if curl -fL --create-dirs -o "$d.part" "$u" && sha256sum -c --status <<<"$h  $d.part"; then
                    mv -- "$d.part" "$d"
                else
                    rm -f -- "$d.part"; warn "$n: could not fetch ${d##*/}"
                fi
            done < "$c/fetch"
        fi
        # A crate's own .desktop puts it in the app launcher (Super+R).
        for d in "$c"*.desktop; do [[ -e $d ]] && ln -sf -- "$d" ~/.local/share/applications/; done
    done
    find ~/.local/share/applications -xtype l -delete   # entries of removed crates
    # The desktop programs Hyprland starts at login (bar, cards, wallpaper, and those of
    # the modules that are on): start one
    # that isn't running and restart one whose binary changed (cargo copies it again
    # even when unchanged, so compare the bytes the copy runs), through
    # Hyprland itself, since a copy started from this shell would die with it.
    if [[ -n ${HYPRLAND_INSTANCE_SIGNATURE-} ]] && ! game; then
        for n in $(grep -ohP 'exec_cmd\(os.getenv\("HOME"\) \.\. "/.local/bin/\K[a-z]+(?="\))' "$DOTFILES/hypr/hyprland.lua" $(cat "$AOS/hypr-layers" 2>/dev/null)); do
            d=$(pgrep -xu "$USER" "$n") || true
            [[ $d == +([0-9]) ]] && cmp -s "/proc/$d/exe" ~/.local/bin/"$n" && continue
            [[ -z $d ]] || kill $d   # every copy: two left running draw twice
            hyprctl -q dispatch "hl.dsp.exec_cmd(\"$HOME/.local/bin/$n\")" && ok "${d:+re}started $n"
        done
    fi
    # Crates installed from this repo, or a copy of it that is gone, that it
    # no longer builds (deleted, or their layer is off): uninstall them, with
    # any LADSPA plugin. cargo refuses a record whose binary is already gone,
    # so a stand-in file lets it finish.
    local root; root=$(realpath "$REPO")
    while read -r n _ d; do
        d=${d#(} d=${d%):}
        [[ $d == "$root"/tools/crates/* || ($d == */tools/crates/* && ! -d $d) ]] || continue
        [[ -f $d/src/main.rs ]] && { [[ ! -f $d/layer ]] || on "$(<"$d/layer")"; } && continue
        [[ -e ~/.local/bin/$n ]] || : >~/.local/bin/"$n"
        pkill -xu "$USER" -- "$n" || true   # a desktop program of a module turned off
        cargo uninstall -q --root ~/.local "$n" && rm -f ~/.local/lib/ladspa/"$n".so || warn "could not uninstall $n"
    done < <(cargo install --list --root ~/.local | grep -v '^ ')
    # Module "claude": Claude Code from its native installer, kept current on every
    # run (the Claude app turns its auto-updater off for the CLIs it starts).
    # Turned off after an install had it: removed (your ~/.claude stays).
    if on claude; then
        if [[ -x ~/.local/bin/claude ]]; then
            ~/.local/bin/claude update >/dev/null 2>&1 || warn "claude update failed"
        else
            curl -fsSL https://claude.ai/install.sh | bash
        fi
    elif [[ " $(cat "$AOS/layers" 2>/dev/null) " == *" claude "* && -e ~/.local/bin/claude ]]; then
        rm -rf ~/.local/bin/claude ~/.local/share/claude && ok "removed Claude Code"
    fi
    on gaming && [[ ! -x ~/Applications/EpicGamesLauncher-x86_64.AppImage ]] &&
        warn "Epic: download the AppImage from https://launcher.epicgames.com to ~/Applications and chmod +x it"
    ok "tools"
}

# Unit state from dotfiles/units.txt: enable, disable, mask, or dbus (D-Bus start only).
units() {
    local scope state unit f s a n
    while read -r scope state unit; do
        f=$(uflag "$scope"); s=sudo; [[ $scope == user ]] && s=
        uexists "$f" "$unit" || { warn "$unit not installed, skipped"; continue; }
        if [[ $state == dbus ]]; then
            a=$(ualias "$unit") || true
            [[ -n $a ]] || die "$unit has no D-Bus alias"
            sudo systemctl disable -q -- "$unit"
            sudo ln -sf -- "$(systemctl show -P FragmentPath -- "$unit")" "/etc/systemd/system/$a"
        else
            # A user timer or socket turned on starts now, not at the next login.
            n=; [[ $scope == user && $state == enable && ($unit == *.timer || $unit == *.socket) ]] && n=--now
            $s systemctl $f "$state" $n -q -- "$unit"
        fi
        ok "$state $unit"
    done < <(unitlist)
    sudo systemctl daemon-reload
    systemctl --user daemon-reload
}

(( $# )) || set -- packages links tools units
renamed
for step; do
    case $step in packages|links|tools|units) "$step" ;; *) die "unknown step: $step" ;; esac
done
relaunch
# Module "welcome": the first-run setup shows at the first login after a fresh install.
# A machine installed before the module existed was set up already: mark it done.
if (( $# == 4 )) && on welcome && [[ -s $AOS/layers && " $(<"$AOS/layers") " != *" welcome "* ]]; then
    touch "$AOS/welcome-done"
fi
# What a full run applied, so Dial can tell a module change still waiting for it.
(( $# < 4 )) || echo "$LAYERS" > "$AOS/layers"
(( $# < 4 )) || ok "Agent OS is installed. Reboot and log in; Super+H lists every keybind."
