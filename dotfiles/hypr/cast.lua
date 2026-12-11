-- Module "cast": recording and live streaming through aoscast (tools/crates/aoscast).
-- No window: the bar shows REC / LIVE (click to stop); the companion app has the controls.
local aoscast = os.getenv("HOME") .. "/.local/bin/aoscast "
hl.bind("ALT + Print",         hl.dsp.exec_cmd(aoscast .. "toggle record"), { description = "Cast: record the screen, or stop" })
hl.bind("ALT + SHIFT + Print", hl.dsp.exec_cmd(aoscast .. "toggle stream"), { description = "Cast: go live, or end the stream" })
hl.bind("CTRL + ALT + Print",  hl.dsp.exec_cmd(aoscast .. "mark"),          { description = "Cast: mark this moment in the recording" })
