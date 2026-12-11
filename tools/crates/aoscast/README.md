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
- **Companion app:** the Cast tab records, goes live, marks, and shows the
  stream's bitrate and dropped data, with quick bitrate and frame-rate picks.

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
- **Encode:** H.264 on NVIDIA NVENC, VA-API (AMD, Intel) or x264 when there is
  no GPU encoder, at constant bitrate with a keyframe every 2 s. On NVIDIA,
  OpenGL takes the screen's frames straight from the compositor and scales
  them on the GPU before NVENC (no CUDA toolkit needed). Audio is the desktop and the mic mixed into AAC.
- **Outputs:** each is a branch hung off the encoded stream, started on the
  next keyframe and closed with its own end-of-stream: fragmented MP4 to disk,
  FLV over RTMP(S), or MPEG-TS over SRT.
- **Cost:** `aoscast serve` starts on the first command (socket activation) and
  exits a minute after the last recording or stream ends. Nothing runs while
  you aren't casting. GStreamer (LGPL, linked dynamically) does the media
  work; Cast is its own code, MIT.

## Coming next

Scenes and sources composited on the GPU (screen, window, camera, image,
text), scene changes driven by your agent's activity, a live agent-trace
overlay, and highlight clips cut from the marks.
