-- Module "lattice": your files and the network's shares as a graph (tools/crates/lattice).
-- A normal tiled window; nothing runs while it is closed.
local lattice = os.getenv("HOME") .. "/.local/bin/lattice"
hl.bind("SUPER + G", hl.dsp.exec_cmd("pkill -x lattice || " .. lattice), { description = "Lattice: your files as a graph" })
