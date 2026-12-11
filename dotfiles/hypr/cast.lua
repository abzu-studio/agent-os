-- Module "cast": recording and live streaming through aoscast (tools/crates/aoscast).
-- No window: the bar shows REC / LIVE (click to stop); the palette and the companion
-- app have the same actions. Super-based, so any keyboard has them.
local aoscast = os.getenv("HOME") .. "/.local/bin/aoscast "
hl.bind("SUPER + SHIFT + R", hl.dsp.exec_cmd(aoscast .. "toggle record"), { description = "Cast: record the screen, or stop" })
hl.bind("SUPER + SHIFT + L", hl.dsp.exec_cmd(aoscast .. "toggle stream"), { description = "Cast: go live, or end the stream" })
hl.bind("SUPER + SHIFT + M", hl.dsp.exec_cmd(aoscast .. "mark"),          { description = "Cast: mark this moment in the recording" })
hl.bind("SUPER + SHIFT + C", hl.dsp.exec_cmd(aoscast .. "scene next"),    { description = "Cast: switch to the next scene" })
