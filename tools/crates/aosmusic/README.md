# aosmusic

YouTube Music for Agent OS (module `music`), without a browser. yt-dlp finds a
song's audio stream and mpv plays it, audio only. aosmusic is the small
daemon in between: queue, radio, home feed, library, likes, and a socket the
companion tab, the Super+Y picker and the CLI talk to.

![YouTube Music on the companion app: the song playing with its controls, and the home feed](companion.jpg)

**Terms.** YouTube Music has no public API, and playing its streams outside
YouTube's own player breaks YouTube's terms of service. The risk is YouTube
throttling or blocking these requests, or yt-dlp breaking until it is updated
(`sudo pacman -Syu yt-dlp`). Signed out, no Google account is used and likes are kept
on this machine. Signed in, your account reads its feed, library, likes and
radio and sends your likes, as YouTube Music's web page would; songs' streams
are still fetched without it, so a block on those never touches the account
(and plays don't reach your history). There are no ads.

```
aosmusic pick          # your feed; type to search (Super+Y)
aosmusic play <video id> [LM|open]            # LM: on through your likes, open: the opened list
aosmusic toggle | next | prev | like | seek 90 | vol 40 | up 2
aosmusic search daft punk | likes | home | library | open <id> | state    # JSON
aosmusic login | logout                       # your YouTube Music account
aosmusic quit          # stop and close the player now
```

## How it works

```
app tab ─ aospad ─┐                                              ┌─ yt-dlp (search, radio, stream URL)
Super+Y picker ────┼─ $XDG_RUNTIME_DIR/aosmusic.sock ─ aosmusic ─┤
aosmusic <cmd> ────┘                                              └─ mpv --no-video (JSON IPC) ─ MPRIS "YouTube Music"
```

- **On demand.** `aosmusic.socket` starts the daemon on the first command.
  mpv starts on the first song and quits after ten minutes with nothing
  playing and nobody watching; the daemon exits 30 s later. yt-dlp runs only
  for a search, a song's stream or the radio, then exits.
- **Cost.** mpv about 95 MB PSS while it plays (Brave with YouTube Music's page
  was about 600 MB). The daemon is one ~450 KB binary at under 1 MB PSS,
  single-threaded in `poll(2)`.
- **Start time.** A song's stream takes about 3 s to find, and YouTube holds a
  fresh stream back a few seconds more, so the first song starts in 3 to 9 s.
  The next song in the queue is found while the current one plays, so Next
  and the move to the next song are instant. Streams expire after some hours;
  after a long pause aosmusic fetches a fresh one once and resumes.
- **Radio.** Playing a song queues YouTube Music's mix for it (Up next), topped
  up as it runs out. Playing a liked song with `LM` queues your likes instead.
- **MPRIS.** mpv-mpris publishes `org.mpris.MediaPlayer2.mpv.YouTube_Music.*`
  with Identity "YouTube Music", title, artist, album and art (`mpris:artUrl`,
  a file in `$XDG_RUNTIME_DIR/aosmusic/`). The mixer's stream is named
  "YouTube Music" too. mpv runs with `--no-config`, so your own mpv settings
  don't change it.
- **Protocol.** One text command per line in; JSON lines out:
  `{"state":{..}}` (sent to `watch`ers on every change), `{"list":"search"|"likes"|"library"|"open","items":[..]}`,
  `{"list":"home","shelves":[{"title":..,"items":[..]}]}` (`null`: the account
  changed, ask again)
  and `{"err":".."}`.
- **Home and library.** YouTube Music's web API (InnerTube, `src/yt.rs`) through
  curl: `FEmusic_home` and its next two pages (cached ten minutes) and
  `FEmusic_liked_playlists`. An artist opens to their Songs playlist; an
  album or playlist opens through yt-dlp's listing.
- **Sign-in.** `aosmusic login` (or Sign in in the companion app) opens Google's own
  sign-in page in a plain Brave window with a throwaway profile in
  `$XDG_RUNTIME_DIR`. You type your password there, never anywhere else, and
  close the window once YouTube Music shows. (Google refuses to sign in a
  browser driven over DevTools, so nothing watches that window.) aosmusic then
  opens the profile headless, reads its youtube.com cookies (only those) over
  the DevTools pipe into `~/.local/share/aosmusic/cookies` (mode 600), and
  deletes the profile. Since no browser keeps
  that session, YouTube doesn't rotate the cookies away. Requests carry them
  with the `SAPISIDHASH` header the web player sends. `logout` deletes them.
- **Likes**, signed out, live in `~/.local/share/aosmusic/likes`, one song per
  line; signed in, they're your account's Liked music.

Dependencies: `rustix` (`poll`), already in the workspace. JSON is read by
hand (`src/json.rs`), SHA-1 for the sign-in header too (`src/yt.rs`).
Packages: `packages/music.txt` (mpv, mpv-mpris, yt-dlp); curl (pacman's own) and Brave are
in the base.

## macOS

![aosmusic on macOS: now playing with seek and volume, and the home feed](macos/screenshot.jpg)

YouTube Music as a macOS app (macOS 26, Apple silicon or Intel), drawn with
the [Liquid Glass UI](https://liquidglass.onemorethink.dev) kit: what's playing with seek, transport, like and volume, and beside it
search, your home feed, library, likes, opened albums and Up next. It is one
more client of this same daemon, bundled inside the app and started by it
when needed; the app watches only while its window shows, and the music
plays on without it. The media keys and Control Center's Now Playing control
it. Playback needs mpv and yt-dlp from [Homebrew](https://brew.sh)
(`brew install mpv yt-dlp`; the app says so when they are missing). Sign-in
opens Google's page in Brave, Chrome or Edge, whichever is installed. Its accent colour follows your Mac's (System Settings, Appearance), or pick one in View > Accent; every Agent OS app shares the pick.
