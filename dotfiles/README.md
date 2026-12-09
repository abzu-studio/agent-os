# dotfiles

Configs live here and are symlinked into place by `scripts/bootstrap.sh --links`.

| Repo path                 | Linked to             | Auto-linked |
|---------------------------|-----------------------|-------------|
| `dotfiles/config/<app>/`  | `~/.config/<app>`     | yes         |
| `dotfiles/home/<file>`    | `~/<file>`            | yes         |
| `dotfiles/system/...`     | `/etc/...`, `/boot/...` | **no**    |

`dotfiles/system/` holds reference copies of system files (ly, Limine).
They are never installed by a script. Per CLAUDE.md, any change to the
bootloader, kernel parameters or display manager needs a written
explanation and rollback before it is copied into place by hand.

Fill this folder by running `scripts/capture.sh` on the machine, then
review `git diff` for secrets before committing.
