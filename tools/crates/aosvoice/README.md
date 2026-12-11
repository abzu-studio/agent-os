# aosvoice

Talk to Agent OS. Hold **Super+Space** and speak, or tap it, speak, and tap
again. Claude does it and answers aloud. Part of the `claude` module: voice
drives Claude Code's streaming session, so it installs with it.

- **Hearing:** on this machine, one model: Parakeet TDT 0.6B v3 (int8,
  ONNX Runtime) on the CPU, so the GPU stays free for games. English,
  Spanish and 23 more European languages, detected per sentence.
- **Doing:** Claude Code (`claude -p`, your subscription) with the Agent OS
  MCP server, `aosvoice mcp`: workspaces, windows, launching apps, volume
  and mic, media, Bluetooth, theme and light/dark, system load. Plus web
  search. Nothing else: no shell, no file edits. A session within ten
  minutes of the last resumes the conversation.
- **Speaking:** Kokoro 82M (ONNX Runtime, CPU), phonemes from espeak-ng
  (English, or Latin American Spanish by the reply). One voice of its own in
  both languages: a blend of Kokoro voices, overridable in
  `~/.config/aosvoice/voice` (default `af_kore:0.6 af_nicole:0.25 am_fenrir:0.15`).
  Claude tags each reply's mood (calm, warm, upbeat, serious), which sets the pace.
- **Look:** no window. Light runs along the screen's edges: it breathes with
  your voice while listening, gathers to the bottom while transcribing, two
  comets circle while Claude thinks, a fast flash and a glass chip naming
  the action when it acts, and sound waves on the bottom edge while it
  talks, under a caption. Clicks pass through.

![speaking](preview.png)

## Cost

Nothing runs until the key is pressed: the press starts `aosvoice daemon`,
which exits a minute after the last exchange, unloading the models and
ending Claude. The overlay's surfaces exist only while voice is active.
While active: about 1 GB RAM (1.2 GB at peak) for Parakeet and Kokoro, no GPU, and
the overlay redraws at the display's rate on the CPU.

## Module

`aostalk` sits on the modules workspace (Super+`): the live state, the
conversation so far, and settings for the voice, the Claude model and spoken or text-only replies. Settings live in
`~/.config/aosvoice/config` and apply at the next key press; the daemon
writes state and log to `$XDG_RUNTIME_DIR/aosvoice/`, which aostalk watches
with inotify, so it idles at zero CPU.

![aostalk](aostalk.png)

## Pieces

- `aosvoice down|up|cancel`: key events (Hyprland binds), starting the daemon if needed.
- `aosvoice mcp`: the MCP server (stdio).
- `aosvoice speak TEXT`: say a line in the configured voice.
- `--preview FILE.ppm PHASE`, `--tts FILE TEXT`, `--stt FILE`: checks. The
  preview draws over `AOSVOICE_BG` (a P6 PPM screenshot) at clock `AOSVOICE_T`.
- Models (1 GB) come from the `fetch` list into `~/.local/share/aosvoice/` (install.sh).
- Packages: onnxruntime-cpu, espeak-ng.
