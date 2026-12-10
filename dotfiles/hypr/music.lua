-- Module "music": YouTube Music through aosmusic (tools/crates/aosmusic).
-- No window: mpv plays the audio; control it from the companion app, the picker or the CLI.
local aosmusic = os.getenv("HOME") .. "/.local/bin/aosmusic "
hl.bind("SUPER + Y", hl.dsp.exec_cmd(aosmusic .. "pick"), { description = "YouTube Music: your feed, search and play" })
