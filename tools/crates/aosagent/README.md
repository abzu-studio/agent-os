# aosagent

The agent registry. Agent OS is built around an AI agent, but not one in
particular: Claude Code, Codex, Gemini CLI or any other. Everything
agent-aware asks this library which agents exist and which one is yours,
instead of naming one.

- **Known agents** are listed in [`dotfiles/agents.txt`](../../../dotfiles/agents.txt):
  id, label, colour, process names, how each takes a first prompt, and a
  desktop app if it has one. Add or change one in `~/.config/agent-os/agents.txt`
  (same format; the same id replaces the repo's line).
- **Yours** is the id in `~/.config/agent-os/agent`; unset, the first one
  installed, in the list's order.
- **Which process is an agent:** `aosagent::of(exe, arg1)` matches the
  executable's name (a truncated 15-byte `comm` by prefix), or for a CLI run
  by node, bun, deno or python, its script's name.

The list is read once per process (two small files), with no dependencies.
