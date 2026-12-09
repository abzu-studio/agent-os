-- cosbar autostart. Add this block to ~/.config/hypr/hyprland.lua
-- (or merge it into an existing hl.on("hyprland.start", ...) handler).
-- To remove the bar, delete the block and run: pkill -x cosbar
hl.on("hyprland.start", function()
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/cosbar")
end)
