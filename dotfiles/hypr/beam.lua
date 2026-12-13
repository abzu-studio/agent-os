-- Module "beam": recording and live streaming through beam (tools/crates/beam).
-- No window: the bar shows REC / LIVE (click to stop); the palette and the companion
-- app have the same actions. Super-based, so any keyboard has them.
local beam = os.getenv("HOME") .. "/.local/bin/beam "
hl.bind("SUPER + SHIFT + R", hl.dsp.exec_cmd(beam .. "toggle record"), { description = "Cast: record the screen, or stop" })
hl.bind("SUPER + SHIFT + L", hl.dsp.exec_cmd(beam .. "toggle stream"), { description = "Cast: go live, or end the stream" })
hl.bind("SUPER + SHIFT + M", hl.dsp.exec_cmd(beam .. "mark"),          { description = "Cast: mark this moment in the recording" })
hl.bind("SUPER + SHIFT + C", hl.dsp.exec_cmd(beam .. "scene next"),    { description = "Cast: switch to the next scene" })
