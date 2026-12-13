-- Module "post": Mail through post (tools/crates/post).
-- A normal tiled window; the engine behind it starts on demand and exits idle.
local post = os.getenv("HOME") .. "/.local/bin/post"
hl.bind("SUPER + O", hl.dsp.exec_cmd(post), { description = "Mail: your agent's brief, then one thread at a time" })
