# aosclaude

Claude Code in an Agent OS window: the liquid-glass, borderless look of the
rest of the desktop, a few MB instead of an Electron app, and everything the
`claude` CLI can do.

![aosclaude preview](preview.png)

- **Open it** with Super+A (or the Claude button in [aosbar](../aosbar)).
  From the desktop it opens in the folder you last worked in;
  `aosclaude DIR [PROMPT]` opens a folder, and starts with a prompt.
- **Chat**: replies stream in as markdown (headings, lists, tables, code
  blocks with Copy, links that open in the browser). Thinking folds away.
- **Tools**: each call is one row (status, tool, file or command); click
  to open it. Edits and writes open as diffs; Bash shows its output; agents
  list their steps; to-do lists show their state; failures show in red.
- **Permissions**: Claude's request shows above the input: **Allow**
  (Ctrl+Enter, so a stray Enter never runs a tool), **Always allow** the rule Claude Code suggests (saved like the
  CLI's "don't ask again"), or **No** (Esc). Type something first and No
  tells Claude what to do instead.
- **Plan mode**: the plan opens in the conversation; approve it with
  auto-accepted edits or asking before edits, or type feedback to keep
  planning. **Questions** (AskUserQuestion) show their options as rows;
  pick, or type your own answer.
- **Projects**: a project is a folder; the header's folder switches between
  recent ones. Each project's threads are tabs under the header, each its
  own Claude Code session (+ or Ctrl+T opens one, Ctrl+W closes, Ctrl+Tab
  and Ctrl+1..9 switch). A dot marks a tab that is working (blue), waiting
  for an approval (yellow) or has news. Open tabs come back next time.
- **Coordinator**: the project's first tab. You plan with it and it does
  the work in threads: it can start a thread with a full brief, message
  one, read one and list them, and when a thread it started ends a turn it
  is told, so it can report back. Its session resumes per project. These
  tools are served by aosclaude itself over the CLI's control channel (an
  SDK MCP server), so they only ever touch this window's threads.
- **claude.ai projects** (the cloud ones, as in Claude Desktop) open in a
  Brave app window: Super+Ctrl+A or "Claude Projects" in the launcher.
- **Header**: model, effort, permission mode (Shift+Tab cycles), MCP
  servers (click one to turn it off, on, or reconnect), and Sessions
  (resume any past session of the project in a tab, history replayed).
- **Input**: Enter sends, Shift+Enter is a new line, `/` lists every slash
  command and skill Claude Code offers, Up recalls earlier prompts, Ctrl+V
  pastes text or an image, Esc interrupts. Messages sent while Claude works
  queue behind it.
- **Status line**: what Claude is doing, context used, session cost and the
  Claude Code version. A permission request or a finished turn sends a
  notification when the window isn't focused.
- **Select** any text in the conversation and Ctrl+C copies it. Ctrl+= and
  Ctrl+- zoom (remembered), Ctrl+N new thread, Ctrl+O sessions,
  `/cd PATH` switches folder.

## How it works

The window runs `claude -p` in its SDK mode (`--input-format stream-json
--output-format stream-json --permission-prompt-tool stdio`), the same
protocol the Agent SDK uses, so new Claude Code features arrive with `claude
update`, not with a new aosclaude. Each tab is one `claude` process, started
when you first type in its tab or it is sent a message, so open and restored
tabs cost nothing until used. Each `claude` dies with the window, however it
ends. Sessions are Claude Code's own transcripts under
`~/.claude/projects`, so the CLI and this window resume each other's.

Drawing is the aos stack (smithay-client-toolkit, shared-memory buffers, no
GPU, the aosglass lens for buttons) plus `cosmic-text` for real text: shaping,
wrapping, emoji and CJK fallback, selection and the editor. Only the
system's sans, mono and fallback faces are loaded. `pulldown-cmark` parses
markdown, a paragraph at a time, so a streaming reply re-lays only its last
paragraph. Single-threaded: it sleeps in `poll(2)` on Wayland and the CLI's
pipes (every tab's), and paints only on a frame callback, so a hidden window costs
nothing.

| | aosclaude |
|---|---|
| Closed | nothing running |
| Open, idle | sleeping in `poll(2)`; no timers |
| Working | redraws on output and a 9 fps spinner |

Dependencies: `smithay-client-toolkit` (with `xkbcommon` for keymaps and
compose), `cosmic-text`, `pulldown-cmark`, `serde_json`, `rustix`,
`aosglass`. Runtime: Claude Code (`install.sh` installs and updates it),
fontconfig's `fc-match`, `notify-send` and `xdg-open`.

## Install

`install.sh tools` builds `~/.local/bin/aosclaude`, links `aosclaude.desktop`
into the launcher and runs `claude update`.

`aosclaude --preview out.ppm` renders a sample conversation without Wayland
(`AOSCLAUDE_MENU=model|mode|mcp` opens a menu in it).

## Remove

```sh
rm -r ~/.local/bin/aosclaude ~/.local/share/applications/aosclaude.desktop ~/.local/state/aosclaude
```
