# Shared helpers. Sourced, not executed.
# shellcheck shell=bash
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOTFILES="$REPO/dotfiles"
PACKAGES="$REPO/packages"
ZONE=America/Puerto_Rico   # system time zone; NTP via systemd-timesyncd

if [[ -t 1 ]]; then c_ok=$'\e[32m' c_warn=$'\e[33m' c_err=$'\e[31m' c_off=$'\e[0m'; fi
ok()   { printf '%s ok%s   %s\n' "${c_ok-}" "${c_off-}" "$*"; }
warn() { printf '%s warn%s %s\n' "${c_warn-}" "${c_off-}" "$*" >&2; }
die()  { printf '%s err%s  %s\n' "${c_err-}" "${c_off-}" "$*" >&2; exit 1; }

# Package names from packages/<list>.txt, without comments or blank lines.
list() { sed -e 's/#.*//' -e 's/[[:space:]]*$//' -e '/^$/d' "$PACKAGES/$1.txt"; }

# Manifest entries as "kind src dst", with ~ expanded.
manifest() {
    local kind rel dst
    while read -r kind rel dst; do
        [[ -z $kind || $kind == \#* ]] && continue
        printf '%s %s %s\n' "$kind" "$DOTFILES/$rel" "${dst/#\~/$HOME}"
    done < "$DOTFILES/manifest.txt"
}

# Ask before a step.
confirm() { read -rp "$* [y/N] " a; [[ $a == [yY] ]]; }
