# Cast (aoscast)

Screen recording and live streaming for Agent OS (module `cast`), on the
GPU's own video encoder. Record, go live, or both at once from one capture
and one encode. Built so your AI agent can run it as easily as you can.

## Use it

- **Record:** **Super+Shift+R** (or *Cast: record the screen* in the palette), or `aoscast record`. The first time, pick a
  screen or a window; Cast remembers it (`aoscast pick` asks again). Files land
  in `~/Videos/Cast` as MP4 that stays playable even if the machine crashes
  mid-recording.
- **Go live:** set your service's ingest URL once, keep the key in the keyring,
  then **Super+Shift+L** or `aoscast stream`:

  ```sh
  aoscast set server rtmp://live.twitch.tv/app   # or rtmps://…, srt://host:port
  aoscast key < key.txt                          # stored with secret-tool, never in a file
  ```

  A stream can start and end while a recording runs, and a slow network drops
  stream data instead of holding the recording up.
- **Mark a moment:** **Super+Shift+M** or `aoscast mark "agent finished the
  refactor"` writes the time and label next to the recording
  (`Cast <date>.marks`), ready for chapters and highlight clips.
- **Stop:** the bar shows **REC** / **LIVE** while either runs; click it, or
  `aoscast stop` (`stop record`, `stop stream` for one).
- **Highlights:** `aoscast clips` cuts a clip for each mark of your newest
  recording (20 s before the mark to 10 s after; marks that fall close together
  share one clip), copied without re-encoding, next to it as `Cast <date> · 01 <label>.mp4`. `aoscast clips FILE` for an
  older one; *Cut highlights* in the companion app does the same.
- **Scenes:** **Super+Shift+C** or `aoscast scene next` (or `aoscast scene
  Talk`) glides to another layout while you record or stream; see *Scenes*.
- **Companion app:** the Cast tab records, goes live, marks, cuts highlights, switches scenes
  from a deck of big buttons, and shows the stream's bitrate and dropped data,
  with quick bitrate and frame-rate picks.

## For agents

Every command answers with one JSON line, so any agent can drive Cast from a
shell tool:

```sh
$ aoscast status
{"state":{"rec":42,"live":null,"enc":"nvenc","file":"…/Cast 2026-12-11 17-30-05.mp4","mb":31,"kbps":0,"drops":0,"marks":1,…,"err":""}}
```

`rec` and `live` are seconds running (null when off); `err` is empty when the
last command worked (the exit status says the same). `aoscast watch` streams a
line a second while something runs.

Cast also follows your agents by itself, whichever agent you use. While it
records or streams it watches the notification centre's agent state (one
inotify watch, nothing polls) and:

- **marks the recording** when an agent starts working (`agent starts`), asks
  you something (`agent asks`) and finishes (`agent done`), so `aoscast clips`
  gives you the highlights of a session without touching a key;
- **switches scenes** when the scenes file says so:

  ```
  on working Talk     # an agent is working: show the Talk scene
  on asking Screen    # it needs you: back to the full screen
  on idle Screen
  ```

## Scenes

A scene is a layout of sources on the canvas, in `~/.config/aoscast/scenes`.
Each source line is a kind, its box as `x y width height` in percent of the
canvas, then its argument; later lines draw on top:

```
scene Screen
screen 0 0 100 100

scene Talk
color  0 0 100 100 #1a1f4a
screen 3 10 62 62
camera 68 30 28 40 /dev/video0

scene Be right back
image 0 0 100 100 ~/Pictures/brb.png
```

Kinds: `screen` (what you picked), `camera` (a V4L2 device, `/dev/video0` if
none is given), `image` (PNG or JPEG), `color` (`#rrggbb`) and `agent`: your
agents' state as an Instrument panel (idle, working with a heartbeat trace,
or asking you in the signal colour), in the OS theme. Cast draws it with the
OS kit only when the state changes and repeats that frame in between (about
1.5% of a core while recording):

```
scene Screen
screen 0 0 100 100
agent  2 80 30 16
```
 Pictures keep
their shape inside the box; a colour fills it. A source used in several scenes
is opened once, and switching glides each one to its new box (and fades the
ones that leave) in about a third of a second. With no file, Cast records the
screen alone. The file is read when a recording or stream starts.

## Settings

`aoscast set` lists the keys; changes apply to the next start.

| Key | Default | |
|---|---|---|
| `server` | none | `rtmp://`, `rtmps://` or `srt://` ingest URL, without the key |
| `bitrate` | `8000` | video kbit/s |
| `fps` | `60` | |
| `size` | `native` | e.g. `1920x1080` |
| `encoder` | `auto` | `nvenc`, `vaapi` or `x264` |
| `desktop` | `default` | the sound you hear; `off`, or a source name |
| `mic` | `default` | `off`, or a source name (a mixer bus works too) |
| `audio` | `160` | AAC kbit/s |
| `dir` | `~/Videos/Cast` | |

## How it works

- **Capture:** the screen-cast portal (xdg-desktop-portal-hyprland) shares the
  screen as a PipeWire stream; the portal's restore token skips the picker
  next time. The picker is the OS command palette (`aospal --pick`) listing
  screens and windows, for every app that shares the screen while the module
  is on.
- **Compose:** every source is uploaded to OpenGL and the scene is drawn on the
  GPU (`glvideomixer`); boxes and fades move only while a scene changes, then
  nothing is recomputed.
- **Encode:** H.264 on NVIDIA NVENC, VA-API (AMD, Intel) or x264 when there is
  no GPU encoder, at constant bitrate with a keyframe every 2 s. On NVIDIA the
  composed frame goes from OpenGL straight into NVENC (no CUDA toolkit
  needed). Audio is the desktop and the mic mixed into AAC.
- **Outputs:** each is a branch hung off the encoded stream, started on the
  next keyframe and closed with its own end-of-stream: fragmented MP4 to disk,
  FLV over RTMP(S), or MPEG-TS over SRT.
- **Cost:** `aoscast serve` starts on the first command (socket activation) and
  exits a minute after the last recording or stream ends. Nothing runs while
  you aren't casting. GStreamer (LGPL, linked dynamically) does the media
  work; Cast is its own code, MIT.

