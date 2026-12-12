# aosclip

Clipboard history and screenshots for Agent OS.

![The clipboard history on the companion app: recent copies, a screenshot and text read from one, with send-to-desktop on the side](companion.png)

| Key | What it does |
|-----|--------------|
| Super+Ctrl+V | Clipboard history: pick an entry to copy it again |
| Print | Capture a region: saved to `Pictures/Screenshots` and copied |
| Shift+Print | Capture the focused screen |
| Ctrl+Print | Copy the text in a region (OCR) |
| Super+Print | Capture a region and ask your AI agent about it |

- **History.** Every copy, text or image, is kept in
  `~/.local/state/aosclip` (private to you), newest first, up to 100 entries
  of up to 16 MiB each. Copying something again moves it to the top.
  Copies a password manager marks as sensitive are never kept.
- **Captures.** Drag over a region: the screen dims and the region stays
  clear, with no outline. Esc cancels.
- **OCR** runs tesseract in every language it has installed: add one with,
  for example, `pacman -S tesseract-data-spa`.
- **Ask** opens your AI agent (Settings > Agent) in a terminal in the
  screenshots folder, with the capture and your question (Enter alone asks
  what it shows).
- **Companion app.** The clipboard tab lists the history: tap an entry to
  copy it on the desktop, write or paste text to send it to the desktop
  clipboard, or capture the desktop.

## Cost

No daemon of its own. `aosclip watch`, run at login, becomes
`wl-paste --watch`, which sleeps on the Wayland socket and runs
`aosclip store` once per copy: no timers, no idle CPU, about 2 MB resident.
Everything else is a short command that exits when done.

## For other tools

The history is a folder of files, one per entry, named by a hash of its
bytes, ordered by modification time. The library (`aosclip::History`) reads
and writes it; from a script or another tool:

```sh
aosclip list        # <id><TAB><one-line preview>, newest first
aosclip copy <id>   # put an entry back on the clipboard
aosclip delete <id>
aosclip clear
```

## macOS

![aosclip on macOS: the menu-bar panel with search, capture buttons and the history](macos/screenshot.jpg)

The same clipboard as a macOS app (macOS 26, Apple silicon or Intel), in the
menu bar, drawn with the [Liquid Glass UI](https://liquidglass.onemorethink.dev)
kit: the history with search (click an entry to copy it
again), **Capture** (a region, saved to `Pictures/Screenshots` and copied),
**Text** (the text in a region, read by macOS's Vision) and **Ask** (a region
and a question, opened with your AI agent in Terminal). It keeps the same
history folder as on Linux through this binary (`store`, `list`, `get`,
`delete`, `clear`, `ask`), bundled inside the app. macOS has no clipboard
event, so the app reads the pasteboard's change count twice a second, a
single integer the system coalesces; copies a password manager marks as
concealed are never kept. The first capture asks for Screen Recording
permission. Its accent colour follows your Mac's (System Settings, Appearance), or the one picked in View > Accent in another Agent OS app.
