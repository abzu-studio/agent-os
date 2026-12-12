# Agents

Agent OS is built around an AI agent, but not one in particular. Claude Code
is the default; Codex, Gemini CLI and any other command-line agent work the
same way. Everything agent-aware on the desktop (**Super+A**, the bar's spark,
the palette's last row, **Super+Print**, live session cards, the task
manager's agent graphs) follows the agent you pick.

## Pick your agent

1. Turn on its module in Settings (**Super+I**, Modules), then **Install
   now**: `claude`, `codex` or `gemini`. You can have several.
2. Choose the one the desktop uses in Settings, Agent, or in a terminal:

```sh
aosagent list        # known agents: installed, and which is yours
aosagent use codex   # make Codex yours
```

Until you choose, the first installed agent in the list is yours. Open it once
(**Super+A**, or its command in a terminal) and sign in with its own flow.

## Where your agent shows up

| Where | What it does |
|---|---|
| **Super+A**, or the bar's spark | Opens your agent: its desktop app if it has one, else a terminal |
| Command palette (**Super+K**) | Anything that isn't an app, window or setting: the last row asks your agent, in a terminal with your words as the first prompt |
| **Super+Print** | Select a region, type a question: your agent gets the screenshot and the question |
| Live cards and **Super+N** | A card per agent session: what it is doing, Waiting for you, or Done with its last line |
| Bar | How many sessions are at work, beside the spark, highlighted while one waits for you |
| Task manager | CPU, memory and GPU split into what agents use and everything else |
| Companion app | Each session as a live trace on every tab; answer requests from the Home and Activity tabs |

## Approve from anywhere

When an agent asks permission to run a tool, its card shows the full command
with **Allow** and **Deny**. Answer on the card, in the companion app, or in
the agent itself: whichever comes first wins, and the card clears everywhere.

| Agent | Live cards | Allow and Deny |
|---|---|---|
| Claude Code (`claude`) | yes | yes |
| Codex (`codex`) | yes | yes |
| Gemini CLI (`gemini`) | yes | no: the card says it is waiting, and you answer in Gemini |

Each agent module installs its hooks system-wide, for every user, so this
works in any project without setup.

## Voice

Hold **Super+Space** and speak, or tap it, speak and tap again. Speech is
recognized on your machine (Parakeet, on the CPU, so the GPU stays free for
games), Claude Code acts on the desktop through Agent OS's own MCP server
(windows, workspaces, apps, volume, media, Bluetooth, theme, system load, and
web search, but no shell and no file edits), and the answer is spoken with a
caption. English, Spanish and 23 more European languages are detected per
sentence.

Voice is part of the `claude` module and uses your Claude subscription.
Nothing runs until you press the key; the voice process exits a minute after
the last exchange. While active it uses about 1 GB of memory. Its settings
(voice, Claude model, spoken or text-only replies) are on the voice panel of
the modules workspace (**Super+`**) and the companion app's Voice tab.

## Keep agents safe

- **Sandbox** (module `sandbox`): every command Claude Code runs is confined:
  writes stay in the project and `/tmp`, secrets such as SSH keys, the
  keyring and browser logins are unreadable, and network goes only to known
  package and code hosts. Sandboxed commands run without prompts, so it is
  safer and faster. See [Sandbox](sandbox.md).
- **Secrets** stay in the keyring, not in plain files ([secrets](secrets.md)).
- **`nopasswd`** gives `sudo` without a password, for agents that run
  unattended. It is off by default: with it on, anything running as you can
  act as root.

## Add your own agent

Agent OS knows Claude Code, Codex, Gemini CLI, Antigravity, opencode, Cursor,
Qwen Code, Aider, Goose, Amp and Crush. Install any of them with its own
installer and it works with **Super+A**, the bar, the palette and the task
manager. To add another, or change how one starts, add a line to
`~/.config/agent-os/agents.txt` (a line with the same id replaces the
built-in one):

```
# <id>  <label>  <processes>  <ask>  <app>  <run>
myagent  Mine     myagent      -p     -      --print
```

| Field | Meaning |
|---|---|
| `processes` | Executable names, comma-separated; the first is the command a terminal runs. For a CLI run by node, bun, deno or python, its script's name |
| `ask` | The flag before a first prompt; `-` for the prompt alone; `!` if it takes none (it opens with the prompt on the clipboard) |
| `app` | A desktop app to open instead of a terminal, or `-` |
| `run` | Arguments, comma-separated, that make it answer one prompt (which follows) on standard output and exit, such as `-p`; tools that ask it in the background (Mail's sorting and drafts) use this. `!` or left out if it can't |

An agent with hooks can also report its sessions as live cards: have its hooks
run `aoslive hook <id>` with Claude Code's or Gemini CLI's event JSON on
standard input.
