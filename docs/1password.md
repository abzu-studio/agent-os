# 1Password

Installed by `./install.sh` (AUR, [pinned](supply-chain.md)), which also allows brave-origin in `/etc/1password/custom_allowed_browsers`. The app is Electron (an exception to the
no-Electron rule: there is no native 1Password client).

## After installing (in the app)
1. Sign in.
2. Settings > Security: **Unlock using system authentication** (uses your Linux password via polkit).
3. Settings > Developer: **Integrate with 1Password CLI** and **Use the SSH agent**.
4. Settings > General: **Keep 1Password in the system tray** (keeps the agent running).
5. Brave: install the 1Password extension, then restart Brave.
6. Git signing: create or pick an SSH key item, choose **Configure commit signing**,
   and add the public key to GitHub as a *Signing key*.

## Keys
- SUPER+SHIFT+Space: Quick Access (search and copy anywhere)
- SUPER+SHIFT+P: open the app

## Terminal
- `op vault list` tests the CLI integration.
- `ssh-add -l` should list your 1Password keys.
- `op run --env-file=.env -- cmd` injects secrets (`op://vault/item/field`) without writing them to disk.

## Limits
1Password does not fill the ly login screen or sudo prompts, and is not a system keyring
(Secret Service).

## Keyring
The Secret Service keyring is `gnome-keyring` (needed by the Claude desktop app). `/etc/pam.d/ly`
already unlocks it at login; no config change.
