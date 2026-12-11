-- Module "a11y": accessibility (scripts/a11y). Read at every reload, so a change in
-- Settings lands at once: reduced motion turns Hyprland's animations off; high contrast
-- frames the focused window in the accent, so the keyboard's focus is always seen.
local home = os.getenv("HOME")
local a11y = home .. "/.config/agent-os/repo/scripts/a11y "
local function read(p)
    local f = io.open(p)
    if not f then return "" end
    local s = f:read("*a")
    f:close()
    return s
end
local s = "\n" .. read(home .. "/.config/agent-os/a11y")
if s:find("\nstill 1") then
    hl.config({ animations = { enabled = false } })
end
if s:find("\ncontrast 1") then
    local accent = ("\n" .. read(home .. "/.config/agent-os/theme/colors.toml")):match('\naccent *= *"#(%x+)"') or "ffffff"
    hl.config({ general = { border_size = 2, col = { active_border = "rgb(" .. accent .. ")", inactive_border = "rgba(00000000)" } } })
end
hl.on("hyprland.start", function() hl.exec_cmd(a11y .. "apply") end)
hl.bind("SUPER + ALT + S", hl.dsp.exec_cmd(a11y .. "reader toggle"), { description = "Screen reader on / off" })
hl.bind("SUPER + EQUAL", hl.dsp.exec_cmd(a11y .. "text up"), { description = "Larger text" })
hl.bind("SUPER + MINUS", hl.dsp.exec_cmd(a11y .. "text down"), { description = "Smaller text" })
