# aosmusic

YouTube Music for Agent OS (module `music`), without a browser. yt-dlp finds a
song's audio stream and mpv plays it, audio only. aosmusic is the small
daemon in between: queue, radio, likes, and a socket the iPad tab, the
Super+Y picker and the CLI talk to.

**Terms.** YouTube Music has no public API, and playing its streams outside
YouTube's own player breaks YouTube's terms of service. No Google account is
used, so your account isn't at stake; the risk is YouTube throttling or
blocking these requests, or yt-dlp breaking until it is updated
(`yay -Syu yt-dlp`). Likes are kept on this machine, not in your YouTube
account, and there are no ads.

```
aosmusic pick          # search and play (Super+Y)
aosmusic play <video id> [LM]                 # LM: play on through your likes
aosmusic toggle | next | prev | like | seek 90 | vol 40 | up 2
aosmusic search daft punk | likes | state    # JSON
aosmusic quit          # stop and close the player now
```

## How it works

```
iPad tab ─ aospad ─┐                                              ┌─ yt-dlp (search, radio, stream URL)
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
  `{"state":{..}}` (sent to `watch`ers on every change), `{"list":"search"|"likes","items":[..]}`
  and `{"err":".."}`.
- **Likes** live in `~/.local/share/aosmusic/likes`, one song per line.

Dependencies: `rustix` (`poll`), already in the workspace. JSON is read by
hand (`src/json.rs`). Packages: `packages/music.txt` (mpv, mpv-mpris, yt-dlp).
