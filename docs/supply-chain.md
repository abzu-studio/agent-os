# Supply chain

What Agent OS checks so that the code it installs is the code that was reviewed.

## Signed releases

Every weekly release tag (`vYYYY.MM.DD`) is SSH-signed by the release key. Its
public half is in [`.github/release-signers`](../.github/release-signers); the
private half exists only as a secret of the release workflow. Each release also
ships the source as `agent-os-<tag>.tar.gz`, with `SHA256SUMS` and its signature
`SHA256SUMS.sig`. Unsigned releases are not published: the workflow stops if the
key is missing.

`agent-os update` installs a release only if its tag verifies against the
`release-signers` file of the checkout you already have, so a forged tag, or one
signed by a key that a release didn't hand over first, is refused. Settings and
the companion app show whether the waiting release is signed. Nothing extra is
installed for this: git and OpenSSH verify it.

Check a checkout yourself:

```sh
git -c gpg.ssh.program=ssh-keygen -c gpg.ssh.allowedSignersFile=.github/release-signers verify-tag v2026.12.14
```

Check a downloaded tarball (with `release-signers` from a checkout you trust):

```sh
ssh-keygen -Y verify -f release-signers -I release@agent-os -n file -s SHA256SUMS.sig < SHA256SUMS
sha256sum -c SHA256SUMS
```

A new key ships in a release signed by the current one. If the key leaks, delete
the secret, publish a new key and say so in the release notes.

## Pinned AUR packages

AUR packages run their maintainer's build script, so each one is pinned to a
reviewed commit of its AUR repository: the second column of its line in
`packages/*.txt`. `install.sh` clones the repository into
`~/.cache/agent-os/aur`, checks out that commit and builds it with `makepkg`,
which also checks the source checksums the PKGBUILD holds. A newer upstream
commit changes nothing until a pull request moves the pin. There is no AUR
helper: the packages it built are kept in pacman's cache, where
`agent-os update rollback` finds them.

To move a pin (maintainers, or the weekly review):

```sh
agent-os aur              # pins with newer commits upstream
agent-os aur bump owly    # prints the log and full diff since the pin, then moves it
```

Read the whole diff: it is the code `makepkg` runs. Paste it into the pull
request, so the reviewer sees what changed and not only a new hash. CI checks that
every pin is a full commit hash.

## Rust dependencies

`tools/Cargo.lock` pins every crate; CI builds with `--locked` and runs
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (`tools/deny.toml`):
known vulnerabilities and yanked versions fail the build, licenses must be
compatible with MIT, and crates come only from crates.io. Dependabot proposes
updates weekly.

## GitHub Actions

Every action is pinned to a full commit hash, with its version in a comment;
Dependabot moves the hash and the comment together.

## Commit authors

Commits pushed to this repository's own branches (by maintainers, agents and
bots) must carry an author listed in [`.github/authors`](../.github/authors);
the `lint` check fails otherwise. Pull requests from forks are not checked.
