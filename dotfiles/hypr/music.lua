-- Module "music": YouTube Music through aosmusic (tools/crates/aosmusic).
-- The player is YouTube Music's own page in a Brave app window; it lives on a
-- hidden workspace and is driven from the iPad, the picker and the keys below.
hl.window_rule({
    name      = "aosmusic-player",
    match     = { class = "^brave-music\\.youtube\\.com__-Default$" },
    workspace = "special:music silent",
})
local aosmusic = os.getenv("HOME") .. "/.local/bin/aosmusic "
hl.bind("SUPER + Y",         hl.dsp.exec_cmd(aosmusic .. "pick"),       { description = "YouTube Music: search and play" })
hl.bind("SUPER + SHIFT + Y", hl.dsp.workspace.toggle_special("music"), { description = "YouTube Music: show the player" })
