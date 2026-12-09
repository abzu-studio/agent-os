# tools

Cargo workspace for Claude OS tools, CLIs, daemons and APIs. Every crate in
`crates/` is a member automatically.

```sh
cargo build --release          # LTO, 1 codegen unit, panic=abort, stripped
cargo build --profile profiling  # release speed, with symbols for perf
../scripts/bootstrap.sh --tools  # install all crates to ~/.local/bin
```

- `.cargo/config.toml` builds with `target-cpu=native` and has a commented
  mold linker setup for faster links.
- Add shared dependencies under `[workspace.dependencies]` only when they
  earn their place; note binary size and startup impact in the PR.

## Crates

| Crate | What it does |
|-------|--------------|
| `cos` | Claude OS command line. Today: `cos status` (kernel, uptime, load, memory) read straight from `/proc`, zero dependencies, ~330 KB binary. |
| `cosbar` | Top bar for Hyprland: workspaces, a round Claude button in the centre, a fullscreen toggle and a clock. Pure-Rust Wayland layer-shell client, software rendered, event driven (wakes once a minute for the clock). See [`crates/cosbar/README.md`](crates/cosbar/README.md). |
| `keywall` | Wallpaper listing the live Hyprland keybinds, grouped and condensed. Background layer-shell client, redraws only when a config reload changes the binds. See [`crates/keywall/README.md`](crates/keywall/README.md). |
