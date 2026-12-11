-- Module "power": power profiles and sleep when idle (scripts/power). Settings, the bar's
-- gauge and the companion app change them; the saved profile goes on at every login.
hl.on("hyprland.start", function()
    hl.exec_cmd(os.getenv("HOME") .. "/.config/agent-os/repo/scripts/power apply")
end)
