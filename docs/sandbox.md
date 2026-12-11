# Sandbox for agents (module `sandbox`)

Turns on Claude Code's sandbox (module `claude`) for every user, through
`/etc/claude-code/managed-settings.d/60-sandbox.json`. Codex sandboxes its
commands by default. Each shell command Claude Code runs gets its own
bubblewrap namespace:

- **Writes** only in the project it was started in and in `/tmp` (builds
  and scratch worktrees live there).
  `~/.claude`, settings files and `.git/hooks` stay read-only even there.
- **Reads** everywhere except secrets: Claude Code's own list (`~/.ssh`
  private keys, `~/.gnupg`, cloud credentials) plus the keyring files, the
  backup password (`~/.config/agent-os/backup.env`), Brave's saved logins and
  cookies, Claude Code's sign-in and the 1Password agent's folder. These and
  SSH and GPG private keys are denied to the Read tool too.
- **Network** only through a local proxy, to GitHub and the Rust, npm, PyPI
  and Arch package hosts. Anything else is asked for (or, in auto mode,
  judged) like any other permission.
- **No prompts for what stays inside.** A sandboxed command runs without
  asking (`autoAllowBashIfSandboxed`), so agents are both safer and faster.

`sudo`, `pacman`, `yay`, `systemctl`, `journalctl`, `docker` and `podman`
can't work inside a namespace, so they run outside it and go through the
normal permission prompt. A command the sandbox blocks may be retried outside
it, again only with permission.

Cost: no daemon. bubblewrap and socat run only while a command does (a few
milliseconds to set up). Off: remove `sandbox` from the host's `MODULES` and
run `./install.sh`; the settings file goes away with it.

Limits: the keyring itself is reachable over D-Bus from inside the sandbox
(the Secret Service has no per-app access control), and `ssh` can't reach the
network from inside it (git over HTTPS with `gh` works).
