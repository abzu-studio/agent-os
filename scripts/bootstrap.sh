#!/usr/bin/env bash
# Rebuild the machine from the repo. Idempotent: safe to re-run.
#
#   scripts/bootstrap.sh              packages + links + tools
#   scripts/bootstrap.sh --packages   install packages only
#   scripts/bootstrap.sh --links      symlink dotfiles only
#   scripts/bootstrap.sh --tools      build Rust tools into ~/.local/bin
#   scripts/bootstrap.sh --dry-run    show what would happen (combine freely)
#
# Packages: pacman installs packages/pacman.txt with --needed (no reinstalls).
# AUR packages use paru or yay if one is installed; otherwise they are listed.
# Links: only `user` entries in dotfiles/manifest.txt. An existing file that
# is not already our symlink is moved to <target>.bak.<timestamp> first.
# `system` entries (ly, Limine, ...) are never touched.
# Tools: every crate in tools/crates/ is built with the release profile and
# installed to ~/.local/bin (cargo skips crates that are already up to date).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

do_pkgs=0 do_links=0 do_tools=0 dry=0
for arg in "$@"; do
    case "$arg" in
        --packages) do_pkgs=1 ;;
        --links)    do_links=1 ;;
        --tools)    do_tools=1 ;;
        --dry-run|-n) dry=1 ;;
        -h|--help)  sed -n '2,17p' "$0"; exit 0 ;;
        *) die "unknown option: $arg" ;;
    esac
done
(( do_pkgs || do_links || do_tools )) || { do_pkgs=1; do_links=1; do_tools=1; }

run() { if (( dry )); then say "${c_dim}would run:${c_off} $*"; else "$@"; fi; }

install_packages() {
    command -v pacman >/dev/null || die "pacman not found: this script targets Arch"
    local -a native aur missing
    mapfile -t native < <(read_list "$PACKAGES/pacman.txt")
    mapfile -t aur    < <(read_list "$PACKAGES/aur.txt")

    if (( ${#native[@]} )); then
        # Only hand pacman what is not installed yet, so a no-op run is instant.
        mapfile -t missing < <(pacman -T "${native[@]}" 2>/dev/null || true)
        if (( ${#missing[@]} )); then
            run sudo pacman -S --needed --noconfirm "${missing[@]}"
        else
            ok "pacman: all ${#native[@]} packages installed"
        fi
    else
        skip "packages/pacman.txt is empty (run scripts/capture.sh --packages)"
    fi

    if (( ${#aur[@]} )); then
        mapfile -t missing < <(pacman -T "${aur[@]}" 2>/dev/null || true)
        if (( ! ${#missing[@]} )); then
            ok "aur: all ${#aur[@]} packages installed"
        elif command -v paru >/dev/null; then
            run paru -S --needed --noconfirm "${missing[@]}"
        elif command -v yay >/dev/null; then
            run yay -S --needed --noconfirm "${missing[@]}"
        else
            warn "no AUR helper (paru/yay); install these by hand: ${missing[*]}"
        fi
    fi
}

link_one() {  # src(abs, in repo) target
    local src="$1" dst="$2"
    if [[ -L $dst && "$(readlink -- "$dst")" == "$src" ]]; then
        ok "$dst"; return
    fi
    run mkdir -p -- "$(dirname -- "$dst")"
    if [[ -e $dst || -L $dst ]]; then
        local bak
        bak="$dst.bak.$(date +%Y%m%d%H%M%S)"
        run mv -- "$dst" "$bak"
        (( dry )) || warn "backed up $dst -> $bak"
    fi
    run ln -s -- "$src" "$dst"
    (( dry )) || ok "$dst -> ${src#"$REPO"/}"
}

link_dotfiles() {
    local kind rel target src
    while IFS=$'\t' read -r kind rel target; do
        [[ $kind == user ]] || continue
        src="$DOTFILES/$rel"
        [[ -e $src ]] || { skip "dotfiles/$rel (not captured)"; continue; }
        link_one "$src" "$(expand "$target")"
    done < <(manifest_entries)
}

install_tools() {
    command -v cargo >/dev/null || { warn "cargo not found (pacman -S rustup); skipping tools"; return; }
    local crate
    for crate in "$REPO"/tools/crates/*/; do
        [[ -f $crate/Cargo.toml ]] || continue
        # Run from tools/ so tools/.cargo/config.toml (target-cpu etc.) applies.
        (cd "$REPO/tools" && run cargo install --locked --path "$crate" --root "$HOME/.local")
    done
    case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) warn "add ~/.local/bin to PATH" ;; esac
}

(( do_pkgs ))  && install_packages
(( do_links )) && link_dotfiles
(( do_tools )) && install_tools
exit 0
