# aosagent

The agent registry. Agent OS is built around an AI agent, but not one in
particular: Claude Code, Codex, Gemini CLI or any other. Everything
agent-aware asks this library which agents exist and which one is yours,
instead of naming one.

- **Known agents** are listed in [`dotfiles/agents.txt`](../../../dotfiles/agents.txt):
  id, label, process names, how each takes a first prompt, and a
  desktop app if it has one. Add or change one in `~/.config/agent-os/agents.txt`
  (same format; the same id replaces the repo's line). A tool installed on
  its own, without Agent OS, uses the list it was built with.
- **Yours** is the id in `~/.config/agent-os/agent`; unset, the first one
  installed, in the list's order.
- **Which process is an agent:** `aosagent::of(exe, arg1)` matches the
  executable's name (a truncated 15-byte `comm` by prefix), or for a CLI run
  by node, bun, deno or python, its script's name.

## The command

| | |
|---|---|
| `aosagent open` | Open your agent: its desktop app, else a terminal (Super+A, the bar) |
| `aosagent ask [--dir DIR] PROMPT` | A terminal with your agent and a first prompt (the palette, Super+Print); an agent that takes none opens with the prompt on the clipboard |
| `aosagent list` | Known agents: id, label, installed, yours |
| `aosagent use ID` | Make ID yours (Settings > Agent does the same) |

## Agents as modules

Each agent's own module installs it and its hooks, so its sessions show as
live cards ([aoslive](../aoslive)): `claude` (Claude Code and the Claude app,
plus voice control; the default with no host), `codex`, `gemini`. Any other
agent in the list works with Super+A, the bar, the palette and the task
manager once it is installed.

## Cost

The list is read once per process (two small files), with no dependencies.
The command runs only to open or ask, and exits.
