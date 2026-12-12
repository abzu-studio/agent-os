# aosmusic

YouTube Music for Agent OS (module `music`), without a browser. YouTube
Music's own web API answers search, feeds, lists, radio and lyrics; yt-dlp
finds a song's audio stream and mpv plays it, audio only. aosmusic is the
small daemon in between: queue, endless radio, home feed, Explore (charts and
new releases), library, history, likes, synced lyrics, and a socket the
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
aosmusic toggle | next | prev | like | dislike | seek 90 | vol 40 | up 2
aosmusic add <video id> | drop 0 | shuffle | clear   # Up next: play next, remove, shuffle, empty
aosmusic search daft punk | home | explore | likes | library | history | open <id> | lyrics | state    # JSON
aosmusic login | logout                       # your YouTube Music account
aosmusic quit          # stop and close the player now
```

## How it works

```
app tab ─ aospad ─┐                                              ┌─ curl: YouTube Music's API (lists, radio), LRCLIB (lyrics)
Super+Y picker ────┼─ $XDG_RUNTIME_DIR/aosmusic.sock ─ aosmusic ─┼─ yt-dlp (a song's stream URL, nothing else)
aosmusic <cmd> ────┘                                              └─ mpv --no-video (JSON IPC) ─ MPRIS "YouTube Music"
```

- **On demand.** `aosmusic.socket` starts the daemon on the first command.
  mpv starts on the first song and quits after ten minutes with nothing
  playing and nobody watching; the daemon exits 30 s later. curl runs once
  per request; yt-dlp only to find a song's stream, then exits.
- **Cost.** mpv about 95 MB PSS while it plays (Brave with YouTube Music's page
  was about 600 MB). The daemon is one ~450 KB binary at under 1 MB PSS,
  single-threaded in `poll(2)`.
- **Start time.** A song's stream takes about 3 s to find, and YouTube holds a
  fresh stream back a few seconds more, so the first song starts in 3 to 9 s.
  The next song in the queue is found while the current one plays, so Next
  and the move to the next song are instant. Streams expire after some hours;
  after a long pause aosmusic fetches a fresh one once and resumes.
- **Radio.** Playing a song queues YouTube Music's mix for it (Up next): the
  API's `next` with the song's `RDAMVM` mix, then the mix's own next pages as
  it runs out, so it never repeats or runs dry. Playing a liked song with `LM`
  queues your likes instead. Up next can be edited: `add` plays a song next,
  `drop` removes one, `shuffle` and `clear` act on the rest.
- **Dislike** skips the song and keeps it out of every later radio
  (`~/.local/share/aosmusic/disliked`); signed in, it is sent to your account
  too.
- **Lyrics.** `lyrics` asks [LRCLIB](https://lrclib.net) (free, no key) for
  synced lyrics, picking the match closest to the song's length, and YouTube
  Music for its own lyrics tab at the same time; synced lines win
  (`{"lyrics":{"id":..,"lines":[[seconds,"line"],..]}}`, which the apps follow
  as the song plays), else plain text (`"text"`). Asked once per song, kept
  until the daemon exits.
- **MPRIS.** mpv-mpris publishes `org.mpris.MediaPlayer2.mpv.YouTube_Music.*`
  with Identity "YouTube Music", title, artist, album and art (`mpris:artUrl`,
  a file in `$XDG_RUNTIME_DIR/aosmusic/`). The mixer's stream is named
  "YouTube Music" too. mpv runs with `--no-config`, so your own mpv settings
  don't change it.
- **Protocol.** One text command per line in; JSON lines out:
  `{"state":{..}}` (sent to `watch`ers on every change), `{"list":"search"|"likes"|"library"|"open","items":[..]}`,
  `{"list":"home"|"explore","shelves":[{"title":..,"items":[..]}]}` (home `null`: the account
  changed, ask again), `{"lyrics":{..}}`
  and `{"err":".."}`.
- **The API.** YouTube Music's web API (InnerTube, `src/yt.rs`) through curl,
  one small request each, read by one row parser for every list:
  `search` twice at once (everything, for the top result, albums, artists and
  playlists; and songs only), `FEmusic_home` and its next two pages,
  `FEmusic_explore` and `FEmusic_charts` (each cached ten minutes),
  `FEmusic_liked_playlists`, `FEmusic_history`, `VLLM` (your likes, page by
  page), and an album or playlist's own page. An artist opens to their Songs
  playlist. Search, the radio and a list open in well under a second where
  yt-dlp took two to three.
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

Credits: the API notes of [Kaset](https://github.com/sozercan/kaset) (MIT),
a macOS YouTube Music app, showed the way to the radio's continuation,
search's filters, history, lyrics and dislikes; aosmusic's code is its own.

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
it. It has the same Explore, lyrics, history, dislike and Up next editing as
the companion tab. Playback needs mpv and yt-dlp from [Homebrew](https://brew.sh)
(`brew install mpv yt-dlp`; the app says so when they are missing). Sign-in
opens Google's page in Brave, Chrome or Edge, whichever is installed. Its accent colour follows your Mac's (System Settings, Appearance), or pick one in View > Accent; every Agent OS app shares the pick.
