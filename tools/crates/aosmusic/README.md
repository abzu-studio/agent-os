# aosmusic

YouTube Music for Agent OS (module `music`). YouTube Music has no public API,
and apps that pull its audio streams break YouTube's terms. So aosmusic plays
it through **YouTube Music's own web player**, in a Brave app window parked
on a hidden workspace, and gives it an Agent OS front end: the iPad's Music
tab, a search picker on **Super+Y**, and a CLI.

## Use it

```sh
aosmusic login         # once: sign in to Google in the window that opens, then close it
aosmusic pick          # search and play (Super+Y)
aosmusic toggle | next | prev | like | skip | seek 90 | vol 40 | up 2
aosmusic search daft punk | likes | state    # JSON
aosmusic quit          # close the player now
```

**Super+Shift+Y** shows the real player window: for a consent dialog,
a captcha, or anything YouTube asks only a person. Without Premium,
YouTube's ads play; the iPad shows **Skip ad** when one is skippable.

## How it works

```
iPad tab ─ aospad ─┐
Super+Y picker ────┼─ $XDG_RUNTIME_DIR/aosmusic.sock ─ aosmusic ─ DevTools pipe ─ Brave: music.youtube.com
aosmusic <cmd> ────┘                                                                └─ MPRIS (Brave's own)
```

- **On demand.** `aosmusic.socket` starts the daemon on the first command.
  The browser starts on the first command that needs it, closes after ten
  minutes with nothing playing and nobody watching, and the daemon exits
  30 s later. Nothing runs while you don't listen.
- **Lean controller, heavy player.** The daemon is one 430 KB binary at about
  2.5 MB RSS, single-threaded in `poll(2)`. The cost is the browser: about
  600 MB PSS while it runs, which is why it never idles.
- **DevTools over a pipe, not a port.** `--remote-debugging-pipe` (fds 3 and 4)
  means no other local program can drive the signed-in browser. Commands are
  one text line in; JSON lines come out (`{"state":..}`, `{"list":..}`).
- **One file of selectors.** Everything read from or done on YouTube Music's
  page is in [`src/yt.js`](src/yt.js). When YouTube changes its markup, fix it there.
- **Searches don't interrupt music.** They load in a hidden second tab, closed
  after two minutes unused.
- **MPRIS for free.** Brave publishes it
  (`org.mpris.MediaPlayer2.brave.instance<pid>`: title, artist, length, art,
  seek) for anything that reads MPRIS. The name carries a pid and shares its
  prefix with your everyday Brave, so Agent OS's own clients read aosmusic's
  socket (`watch`) instead. aosmix's Now playing shows the stream as "Brave".
- **Hidden window.** Hyprland's rule in `dotfiles/hypr/music.lua` matches the
  app window's class (`brave-music.youtube.com__-Default`) and keeps it on
  `special:music`. The daemon forces Wayland, since a systemd unit lacks
  `XDG_SESSION_TYPE` and Brave would otherwise pick XWayland (another class).
- **First run** shows Brave Origin's welcome page instead of the player, so
  `login` comes first; until then commands answer "run `aosmusic login`".
- **Own profile** in `~/.local/share/aosmusic`, apart from your normal browser.
  `AOSMUSIC_BROWSER` overrides the browser (default `brave-origin`).

Dependencies: `rustix` (`poll`), already in the workspace. JSON is read by
hand (`src/json.rs`).
