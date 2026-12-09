# packages

- `pacman.txt`: explicitly installed native packages (`pacman -Qqen`)
- `aur.txt`: explicitly installed foreign/AUR packages (`pacman -Qqem`)

One package per line. `#` starts a comment. Regenerate with
`scripts/capture.sh --packages`, install with `scripts/bootstrap.sh --packages`.
Prune anything you no longer want before committing: the lists are the
source of truth for a rebuild.
