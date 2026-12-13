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

Every crate with a README (all but `ink`) also has a public page of its own:
a read-only mirror, `abzu-studio/mini-releases-<crate>`, with its history and
signed standalone builds ([how](../docs/supply-chain.md#tool-releases)). Its
README is the mirror's page, so write it for someone who only uses that tool.

| Crate | What it does |
|-------|--------------|
| [`roster`](crates/roster) | Agent registry: which AI agents the system knows (Claude Code, Codex, Gemini CLI, your own), which one is yours, and which processes are agents; `roster open` and `ask` for Super+A, the bar, the palette and screenshots. |
| [`rail`](crates/rail) | Top bar: workspaces with live previews, your AI agent in the centre, Bluetooth, fullscreen toggle and clock. Wakes once a minute. |
| [`pair`](crates/pair) | Bluetooth panel: pair, connect, trust and forget devices; lets phones play audio through the PC. Its library is the D-Bus client the bar and companion app use. |
| [`snip`](crates/snip) | Clipboard history (Super+Ctrl+V), region and screen captures (Print), text from a region by OCR, and a region sent to your AI agent. No daemon of its own. |
| [`ink`](crates/ink) | Library every panel draws with: the software renderer, the theme loader, the font and the Instrument controls (corner ticks, segmented meters, toggles, agent scope traces, springs). |
| [`seed`](crates/seed) | The installer on the Agent OS ISO: full-screen, animated, from welcome to a finished install. Layer `iso`: built only into the image, never installed. |
| [`glance`](crates/glance) | Floating now-playing cards with controls on hover, from MPRIS, notifications, and every AI agent's sessions as scope traces with Allow and Deny; hide under fullscreen windows. |
| [`fader`](crates/fader) | Virtual mixing desk on PipeWire: strips, buses, noise suppression, EQ. The engine is a LADSPA plugin inside PipeWire. |
| [`tune`](crates/tune) | YouTube Music without a browser (module `tune`): yt-dlp finds the stream, mpv plays it; socket-activated. |
| [`seek`](crates/seek) | Command palette (Super+K): apps, windows, settings, keybinds, files and ask your AI agent in one box. Runs only while open. |
| [`deck`](crates/deck) | Companion app: a touch web app for any phone, tablet or browser, served on the LAN with a tab per desktop module; socket-activated. |
| [`dial`](crates/dial) | Dial: display, sound, network, theme and modules, saved to the host's files (Super+I). Its library is the companion app's settings tab. |
| [`gauge`](crates/gauge) | Task manager: CPU, memory, GPU and power graphs that open into their processes. |
| [`scope`](crates/scope) | Voice control (module `claude`): push-to-talk speech recognition on your machine, Claude Code with an Agent OS MCP server, spoken replies. |
| [`backdrop`](crates/backdrop) | The wallpaper: Depth, the theme's accent as low glows under a hairline grid, or the live Hyprland keybinds (Super+Shift+W). Redraws only when what it shows changes. |
