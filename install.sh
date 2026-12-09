#!/usr/bin/env bash
# Turn a fresh Arch install into Agent OS. Idempotent: re-run any time.
#
#   install.sh                     packages, links, tools, units (everything but boot)
#   install.sh packages|links|tools|units   one step
#
# Boot, Secure Boot and the Fortnite (EAC) kernel are separate, because they
# need BIOS visits and reboots: run scripts/secureboot afterwards.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/scripts/lib.sh"
(( EUID )) || die "run as your user, not root (sudo is called when needed)"
[[ $REPO == "$HOME/projects/agent-os" ]] || warn "repo is at $REPO; Hyprland binds expect ~/projects/agent-os"

packages() {
    # [cachyos] goes last so Arch wins for every package both carry (docs/fortnite-eac.md).
    if ! grep -qx '\[cachyos\]' /etc/pacman.conf; then
        sudo pacman-key --recv-keys F3B607488DB35A47 --keyserver keyserver.ubuntu.com
        sudo pacman-key --lsign-key F3B607488DB35A47
        printf '\n[cachyos]\nServer = https://mirror.cachyos.org/repo/x86_64/cachyos\n' | sudo tee -a /etc/pacman.conf >/dev/null
    fi
    sudo pacman -Syu --needed --noconfirm $(list pacman) $(list cachyos)

    if ! command -v yay >/dev/null; then
        local t; t=$(mktemp -d)
        git clone -q https://aur.archlinux.org/yay-bin.git "$t" && (cd "$t" && makepkg -si --noconfirm)
        rm -rf "$t"
    fi
    # 1Password's signing key, from https://support.1password.com/install-linux/
    gpg -k 3FEF9748469ADBE15DA7CA80AC2D62742012EA22 &>/dev/null ||
        curl -fsS https://downloads.1password.com/linux/keys/1password.asc | gpg --import
    yay -S --needed --noconfirm $(list aur)

    [[ $(timedatectl show -p Timezone --value) == "$ZONE" ]] || sudo timedatectl set-timezone "$ZONE"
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
            [[ -e $dst || -L $dst ]] && mv -- "$dst" "$dst.bak.$(date +%s)" && warn "backed up $dst"
            ln -s -- "$src" "$dst"
        else
            cmp -s -- "$src" "$dst" && { ok "$dst"; continue; }
            s=sudo; [[ $dst == "$HOME"/* ]] && s=
            $s install -Dm644 -- "$src" "$dst"
        fi
        ok "$dst"
    done < <(manifest)
    # Active theme is user state (scripts/theme switches it): only set the default once.
    [[ -L ~/.config/agent-os/theme ]] || "$REPO/scripts/theme" --no-reload tokyo-night
}

tools() {
    rustup default stable >/dev/null
    mkdir -p ~/.local/share/applications
    local c d n
    for c in "$REPO"/tools/crates/*/; do
        (cd "$REPO/tools" && cargo install -q --locked --path "$c" --root "$HOME/.local" --target-dir target)
        # A crate that is also a cdylib ships a LADSPA plugin (aosmix's engine).
        n=$(basename "$c")
        if grep -q cdylib "$c/Cargo.toml"; then
            (cd "$REPO/tools" && cargo build -q --release --locked --lib -p "$n")
            install -Dm755 "$REPO/tools/target/release/lib$n.so" ~/.local/lib/ladspa/"$n".so
        fi
        # A crate's own .desktop puts it in the app launcher (Super+R).
        for d in "$c"*.desktop; do [[ -e $d ]] && ln -sf -- "$d" ~/.local/share/applications/; done
    done
    [[ -x ~/.local/bin/claude ]] || curl -fsSL https://claude.ai/install.sh | bash
    [[ -x ~/Applications/EpicGamesLauncher-x86_64.AppImage ]] ||
        warn "Epic: download the AppImage from https://launcher.epicgames.com to ~/Applications and chmod +x it"
    ok "tools"
}

# Unit state from dotfiles/units.txt: enable, disable, mask, or dbus (D-Bus start only).
units() {
    local scope state unit f s a
    while read -r scope state unit; do
        f=$(uflag "$scope"); s=sudo; [[ $scope == user ]] && s=
        uexists "$f" "$unit" || { warn "$unit not installed, skipped"; continue; }
        if [[ $state == dbus ]]; then
            a=$(ualias "$unit") || true
            [[ -n $a ]] || die "$unit has no D-Bus alias"
            sudo systemctl disable -q -- "$unit"
            sudo ln -sf -- "$(systemctl show -P FragmentPath -- "$unit")" "/etc/systemd/system/$a"
        else
            $s systemctl $f "$state" -q -- "$unit"
        fi
        ok "$state $unit"
    done < <(unitlist)
    sudo systemctl daemon-reload
    systemctl --user daemon-reload
}

(( $# )) || set -- packages links tools units
for step; do
    case $step in packages|links|tools|units) "$step" ;; *) die "unknown step: $step" ;; esac
done
