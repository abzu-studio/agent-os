# aosmail

Mail for Agent OS (module `mail`), agent first. When you ask (`b`), your AI
agent reads new mail, sorts it and writes a one-line brief for each; `d` has it
draft a reply. You read a short brief and decide. Nothing is ever sent until
you hold Send.

![Mail: the brief, with three threads that need you, two worth knowing, the rest filed, and a reply drafted by the agent](brief.jpg)

**Super+O** opens the **brief**: what needs you (with the deadline the agent
found), what's worth knowing, and a single line for everything filed
(newsletters, receipts, alerts). **Enter** drops into the **queue**: one thread
at a time, full width, with the reply under it. Write it (`r`), have the agent
draft it (`d`, again for another tone), then hold **Shift+Enter** (or the Send
button) for 0.7 s to send. Quoted history and signatures are folded away; `v`
opens the original (HTML in the browser, sandboxed), `p` saves the attachments.

**Tab** switches to **all mail**: every message of the last 30 days in one
list by day, with its lane; `/` searches it (sender, subject, brief). Nothing
is hidden, the brief just doesn't make you scroll.

| Key | | Key | |
|---|---|---|---|
| `e` | done (archive) | `#` / Del | delete (to Trash) |
| `l` | later (tomorrow morning) | `i` | needs me |
| `u` | read / unread | `z` | undo (6 s) |
| `b` | brief new mail | `d` | draft with the agent |
| `f` | file all worth knowing | `n` | new mail |
| `s` | sync | `?` | all keys |

```
aosmail                 # the window (Super+O)
aosmail add             # add an account, in a terminal
aosmail remove <addr>   # remove one and its keyring entries
aosmail accounts | sync
```

## Accounts

`aosmail add` asks for your address and knows Gmail, Outlook, iCloud,
Fastmail and Yahoo; any other provider works with its IMAP (TLS, 993) and SMTP
(465 or 587 STARTTLS) servers. Accounts are listed in
`~/.config/aosmail/accounts`, one per line:

```
<address>[=<sign-in name>] <imap host[:993]> <smtp host[:587]> <password|google|microsoft> [display name]
```

`=<sign-in name>` is for a provider that signs in with another address than
the one you send from, such as iCloud Mail on your own domain (sign in with
your Apple Account email); `aosmail add` asks for it there.

Passwords (use an app password where your provider offers one) and sign-in
tokens live in the desktop keyring (`secret-tool`, service `aosmail`), never
in a file.

**Sign in with Google or Microsoft** uses your own OAuth client, so no
shared app key ships in the OS. Create a desktop/public client with the mail
scope (`https://mail.google.com/`, or `IMAP.AccessAsUser.All` and
`SMTP.Send` for Microsoft), then add it to `~/.config/aosmail/oauth`:

```
google <client id> [client secret]
microsoft <client id>
```

`aosmail add` then opens the provider's page in your browser and listens on
`127.0.0.1` for the answer (PKCE).

## The agent

The agent is whichever one is active in Agent OS (`aosagent use <id>`), run
headless with the command in the registry's `run` column (`claude -p`,
`codex exec`, `gemini -p`…). It runs only when you ask: `b` briefs the new
mail, `d` drafts one reply. Until then new mail is sorted by simple rules (bulk
and no-reply senders are filed, the rest waits under need-you as unsorted).
`agent = auto` in `~/.config/aosmail/config` has it brief every sync instead.

- It gets new mail in batches of 12, each cut to 1,800 characters, marked as
  untrusted data, and answers one JSON line per message: lane, kind, a one-line
  brief in your language and a deadline. A draft is one more run, for one
  thread, when you press `d`. Instructions inside a message are ignored by
  the prompt, and even a fooled agent can't do anything: its only output is
  text in your window. It runs in an empty folder,
  `~/.local/state/aosmail/agent`, with no tools asked for.
- Sending is yours alone: only your hold on Send (desktop or companion)
  sends, and only the draft you see.
- Mail is sent to the agent's provider like any prompt you type. Leave the
  module off, or pick a local agent, if that's not for you.

## How it works

```
window (Super+O) ─┐                                    ┌─ IMAP / SMTP (rustls)
companion tab ────┼─ $XDG_RUNTIME_DIR/aosmail.sock ─ aosmail serve ─┤
aosmail sync ─────┘                                    └─ your agent, headless
```

- **On demand.** `aosmail.socket` starts the engine on the first command; it
  exits a minute after the last window or tab closes. `aosmail-sync.timer`
  checks every 30 minutes and sends a notification only when something needs
  you. The window checks every two minutes while open. No IMAP IDLE
  connection stays open.
- **Cost.** One ~2.7 MB binary (window and engine), no WebKit, no database:
  the inbox is one JSON file per account in `~/.local/state/aosmail/`, bodies
  are fetched once and kept as plain text for 30 days. TLS is rustls with the
  system's CA bundle.
- **IMAP.** Mail of the last 30 days; the first sync puts the newest 36 unread
  in front of the agent and files the rest as earlier. Done moves the message
  to the account's Archive (`\Archive`, or `\All` on Gmail); sent replies are
  saved to Sent (Gmail and Outlook do that themselves); delete moves it to
  Trash. Opening a thread marks it read on the server; `u` flips it back.
  Done and delete wait 6 s before they reach the server, so `z` takes them back.
- **Replies.** Plain text, threaded (`In-Reply-To`, `References`), with the
  original quoted.
- **Protocol.** One text command per line in, JSON state lines out
  (`{"state":{..}}`): `watch`, `sync`, `brief`, `read <id>`, `seen <id> 0|1`,
  `done|delete|later|focus|fyi|filed <id>`, `undo`, `open|files <id>`,
  `draft <id> <json>`, `redraft <id> <tone>`, `send <id>`, `new <json>`, `fileall`.
  The companion's Mail tab talks the same protocol through aospad.
