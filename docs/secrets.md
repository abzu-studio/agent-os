# Secrets

Apps keep passwords, tokens and keys in the Secret Service keyring,
`gnome-keyring`, instead of in plain files.

- **Unlocked at login.** ly's PAM stack (`/etc/pam.d/ly`, as the package
  ships it) passes your login password to `pam_gnome_keyring`, which unlocks
  the `login` keyring. No prompt, no config change.
- **On demand.** `gnome-keyring-daemon.socket` starts the daemon on first use
  (about 10 MB). Only its `secrets` and `pkcs11` parts run; SSH keys belong to
  ssh-agent or 1Password (module `1password`).
- **Brave** encrypts saved passwords and cookies with a key it keeps in the
  keyring. On a desktop Chromium doesn't recognise, such as Hyprland, it may
  fall back to a fixed built-in key when the keyring isn't reachable yet;
  `~/.config/brave-origin-flags.conf` (`--password-store=gnome-libsecret`)
  rules that out.
- **GitHub CLI and git.** `gh auth login` keeps its token in the keyring, and
  git asks gh for credentials (`gh auth setup-git`). If `gh auth status`
  says the token is in `hosts.yml`, it was saved while the keyring was
  unreachable; move it with `gh auth token | gh auth login --with-token`.
- **Anything else**: `secret-tool store --label=NAME service NAME` saves a
  secret, `secret-tool lookup service NAME` reads it back, for scripts.

What stays in files, by design: SSH keys in `~/.ssh` (or in 1Password), and
Claude Code's own sign-in (`~/.claude/.credentials.json`, mode 600), which
Claude Code manages itself. The `sandbox` module keeps agents' commands away
from both.

Checking: `gh auth status` should say `(keyring)`, and a Brave cookie
database should hold only `v11` values for new cookies.
