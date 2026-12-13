-- Module "trellis": your files and the network's shares as a graph (tools/crates/trellis).
-- A normal tiled window; nothing runs while it is closed.
local trellis = os.getenv("HOME") .. "/.local/bin/trellis"
hl.bind("SUPER + G", hl.dsp.exec_cmd("pkill -x trellis || " .. trellis), { description = "Trellis: your files as a graph" })
