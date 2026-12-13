-- Module "tune": YouTube Music through tune (tools/crates/tune).
-- No window: mpv plays the audio; control it from the companion app, the picker or the CLI.
local tune = os.getenv("HOME") .. "/.local/bin/tune "
hl.bind("SUPER + Y", hl.dsp.exec_cmd(tune .. "pick"), { description = "YouTube Music: your feed, search and play" })
