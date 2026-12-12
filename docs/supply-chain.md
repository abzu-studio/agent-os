# Supply chain

What Agent OS checks so that the code it installs is the code that was reviewed.

## Signed releases

Every weekly release tag (`vYYYY.MM.DD`) is SSH-signed by the release key. Its
public half is in [`.github/release-signers`](https://github.com/abzu-studio/agent-os/blob/main/.github/release-signers); the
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

The installer image is checked the same way with `SHA256SUMS-iso` and its
`.sig` ([installer](installer.md)).

A new key ships in a release signed by the current one. If the key leaks, delete
the secret, publish a new key and say so in the release notes.

## Tool releases

Each tool in `tools/crates` with a README has a read-only mirror,
`abzu-studio/mini-releases-<tool>`, kept by
[`scripts/mini-releases`](https://github.com/abzu-studio/agent-os/blob/main/scripts/mini-releases): its folder's history
(`git subtree split`) plus one commit that adds the license and a note on top
of its README pointing back here. Every push to `main` that touches a tool
updates its mirror; a new tool gets one on its first push.

After each Agent OS release, every tool whose folder, linked workspace crates
or `Cargo.lock` changed gets a release of the same tag on its mirror:
`<tool>-x86_64.tar.gz` (the binaries built for any x86-64 CPU, its `.desktop`
files, README and license), `SHA256SUMS` and `SHA256SUMS.sig`, signed with
the same release key. Check one as above, with `<tool>-x86_64.tar.gz` in
`SHA256SUMS`.

A tool with a macOS app (`tools/crates/<tool>/macos`) also gets
`<tool>-macos.dmg` in the same signed `SHA256SUMS`, built on GitHub's macOS
runner by [`scripts/macos-app`](https://github.com/abzu-studio/agent-os/blob/main/scripts/macos-app). The
apps are ad-hoc signed, not notarized: the release key is what vouches for
them, and macOS asks once before the first launch. Their pages use the
[Liquid Glass UI](https://github.com/bilalgursen/liquid-glass) kit (MIT), copied
at build time from the commit pinned in `tools/macos/web/kit`, with npm packages
locked by `tools/macos/web/package-lock.json`; move the pin in a PR that shows
the kit's diff.

The workflow (`.github/workflows/mini-releases.yml`) pushes with the secret
`MIRROR_TOKEN`: a fine-grained token of `abzu-studio` for all repositories
with Administration and Contents read and write, the least that can create a
mirror for a new tool. Without it the mirrors stand still and nothing fails.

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
bots) must carry an author listed in [`.github/authors`](https://github.com/abzu-studio/agent-os/blob/main/.github/authors);
the `lint` check fails otherwise. Pull requests from forks are not checked.
