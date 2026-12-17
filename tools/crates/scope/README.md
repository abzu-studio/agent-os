# scope

Talk to Agent OS. Hold **Super+Space** and speak, or tap it, speak, and tap
again. Claude does it and answers aloud. Part of the `claude` module: voice
drives Claude Code's streaming session, so it installs with it.

- **Hearing:** on this machine, one model: Parakeet TDT 0.6B v3 (int8,
  ONNX Runtime) on the CPU, so the GPU stays free for games. English,
  Spanish and 23 more European languages, detected per sentence.
- **Doing:** Claude Code (`claude -p`, your subscription) with the Agent OS
  MCP server, `scope mcp`: workspaces, windows, launching apps, volume
  and mic, media, Bluetooth, theme and light/dark, system load. Plus web
  search. Nothing else: no shell, no file edits. A session within ten
  minutes of the last resumes the conversation.
- **Speaking:** Kokoro 82M (ONNX Runtime, CPU), phonemes from espeak-ng
  (English, or Latin American Spanish by the reply). One voice of its own in
  both languages: a blend of Kokoro voices, overridable in
  `~/.config/scope/voice` (default `af_kore:0.6 af_nicole:0.25 am_fenrir:0.15`).
  Claude tags each reply's mood (calm, warm, upbeat, serious), which sets the pace.
- **Look: Scope.** Voice is the one surface that does not wear the theme: it
  has colours, texture and type of its own. One beam draws everything, over
  your live desktop, which falls out of focus under a dark frosted veil but
  stays in use (clicks pass through). Nothing glows: what the beam draws
  reads as matter, satin shapes with a fine grain and a soft rim, in an opal
  that runs from sky and lavender while you talk to rose and peach as the
  agent thinks, works and answers. Type is Inter Light; labels sit in rounded
  pills. Scope dissolves in with the compositor's own fade, the shape easing
  up to its size as it appears, and out by itself: the desktop comes back
  into focus from the middle of the screen outwards, behind a wide soft edge,
  instead of snapping.
  While you talk, the beam is your voice and your words appear as you say them
  (a partial transcript every 0.7 s), and what they name is held in a soft
  slab: open windows, the left or right monitor, workspaces, sound, Bluetooth,
  media, system, theme. A window you name stays sharp where it stands while
  the rest blurs, held by rounded corners, with its name. Tags come from
  this machine, so they only name what is there, and name sound, Bluetooth,
  media or the system and its instrument is up, reading live, before the agent
  has answered. While the agent thinks, the beam knots into a figure of glass
  turning in space, a different one for each request, rippling as its output
  arrives; when it calls a tool, the beam draws what the tool acts on, read
  live while it works: the window itself, outlined and scanned where it
  stands, or, for what is not on this screen, an instrument of the beam's
  own over a darker veil: your monitors with the window sliding to where
  Hyprland puts it, the output level moving to its new value, a radar of
  nearby Bluetooth devices that becomes a link once connected, the playing
  song, the busiest programs as traces, or else the plan, one lane per tool
  call. It answers as a second voice, its words appearing as they are spoken,
  and it can draw a picture for the answer: it adds a short tag to the reply,
  `[drawing|figure|caption|name=number,...]` (about ten tokens, never read
  aloud), and the beam writes the drawing stroke by stroke, swaying in space
  and pulsing with the voice, beside the figure, with the numbers as bars.
  The drawings are built in (weather, clock, dial, arrows, check, cross,
  question, heart, star, note, globe, pin), so a picture costs no more than
  its name; `window NAME` lifts that window instead. Reduced motion holds
  every pose; more contrast covers the desktop instead of veiling it.

![speaking](preview.png)

## Cost

Nothing runs until the key is pressed: the press starts `scope daemon`,
which exits a minute after the last exchange, unloading the models and
ending Claude. Scope's two layers exist only while voice is active. While
active: about 1 GB RAM (1.2 GB at peak) for Parakeet and Kokoro, no GPU. The
still layer is drawn again only when what it says changes; the beam is drawn
at most 60 times a second at half resolution (the compositor scales it up),
touching only its own box: about 2 ms of one core a frame. The blur behind the
veil is the compositor's (module `claude` turns it on for this layer alone),
so it costs GPU time only while voice is open.

## Module

`parley` sits on the modules workspace (Super+`): the live state, the
conversation so far, and settings for the voice, the Claude model and spoken or text-only replies. Settings live in
`~/.config/scope/config` and apply at the next key press; the daemon
writes state and log to `$XDG_RUNTIME_DIR/scope/`, which parley watches
with inotify, so it idles at zero CPU.

![parley](parley.png)

## Pieces

- `scope down|up|cancel`: key events (Hyprland binds), starting the daemon if needed.
- `scope mcp`: the MCP server (stdio).
- `scope ask TEXT`: a typed request, shown and answered as a spoken one
  (the companion's voice tab has a field for it).
- `scope speak TEXT`: say a line in the configured voice.
- `--preview FILE.pam PHASE`, `--tts FILE TEXT`, `--stt FILE`: checks. The
  preview is the overlay alone (RGBA, to lay over a screenshot) at clock
  `SCOPE_T`; PHASE can also be an answer with its cue, such as
  `'[sun|22°|clear tonight] It is clear.'`.
- Models (1 GB) come from the `fetch` list into `~/.local/share/scope/` (install.sh).
- Packages: onnxruntime-cpu, espeak-ng.
