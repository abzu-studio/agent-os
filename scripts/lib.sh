# Shared helpers for capture.sh and bootstrap.sh. Sourced, not executed.
# shellcheck shell=bash

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOTFILES="$REPO/dotfiles"
MANIFEST="$DOTFILES/manifest.txt"
PACKAGES="$REPO/packages"

if [[ -t 1 ]]; then
    c_ok=$'\e[32m' c_warn=$'\e[33m' c_err=$'\e[31m' c_dim=$'\e[2m' c_off=$'\e[0m'
else
    c_ok='' c_warn='' c_err='' c_dim='' c_off=''
fi
say()  { printf '%s\n' "$*"; }
ok()   { printf '%s ok%s   %s\n' "$c_ok" "$c_off" "$*"; }
warn() { printf '%s warn%s %s\n' "$c_warn" "$c_off" "$*" >&2; }
die()  { printf '%s err%s  %s\n' "$c_err" "$c_off" "$*" >&2; exit 1; }
skip() { printf '%s skip %s%s\n' "$c_dim" "$*" "$c_off"; }

# Expand a leading ~ to $HOME.
expand() { local p="$1"; [[ $p == "~"* ]] && p="$HOME${p:1}"; printf '%s' "$p"; }

# Emit manifest entries as "kind<TAB>repo-path<TAB>target", skipping comments.
manifest_entries() {
    local kind src dst _
    while read -r kind src dst _; do
        [[ -z $kind || $kind == \#* ]] && continue
        [[ -z $src || -z $dst ]] && die "bad manifest line: $kind $src $dst"
        printf '%s\t%s\t%s\n' "$kind" "$src" "$dst"
    done < "$MANIFEST"
}

# Print a package list without comments or blank lines.
read_list() { sed -e 's/#.*//' -e 's/[[:space:]]*$//' -e '/^$/d' "$1"; }
