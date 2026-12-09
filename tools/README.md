# tools

Cargo workspace for Agent OS tools, CLIs, daemons and APIs. Every crate in
`crates/` is a member automatically.

```sh
cargo build --release          # LTO, 1 codegen unit, panic=abort, stripped
cargo build --profile profiling  # release speed, with symbols for perf
../install.sh tools             # install all crates to ~/.local/bin
```

- `.cargo/config.toml` builds with `target-cpu=native` and has a commented
  mold linker setup for faster links.
- Add shared dependencies under `[workspace.dependencies]` only when they
  earn their place; note binary size and startup impact in the PR.

## Crates

| Crate | What it does |
|-------|--------------|
| `aosbar` | Top bar for Hyprland: workspaces, a round Claude button in the centre, a fullscreen toggle and a clock. Pure-Rust Wayland layer-shell client, software rendered, event driven (wakes once a minute for the clock). See [`crates/aosbar/README.md`](crates/aosbar/README.md). |
| `aosmusic` | YouTube Music (module `music`) without a browser: yt-dlp finds the stream, mpv plays it (~95 MB); socket-activated, controlled from the iPad tab, SUPER+Y and the CLI, MPRIS as "YouTube Music". See [`crates/aosmusic/README.md`](crates/aosmusic/README.md). |
| `keywall` | Wallpaper listing the live Hyprland keybinds, grouped and condensed. Background layer-shell client, redraws only when a config reload changes the binds. See [`crates/keywall/README.md`](crates/keywall/README.md). |
