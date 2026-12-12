-- Module "mail": Mail through aosmail (tools/crates/aosmail).
-- A normal tiled window; the engine behind it starts on demand and exits idle.
local aosmail = os.getenv("HOME") .. "/.local/bin/aosmail"
hl.bind("SUPER + O", hl.dsp.exec_cmd(aosmail), { description = "Mail: your agent's brief, then one thread at a time" })
