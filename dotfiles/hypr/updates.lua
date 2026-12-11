-- Module "updates": the desktop started, so the last update is good (scripts/update booted).
hl.on("hyprland.start", function () hl.exec_cmd(os.getenv("HOME") .. "/.config/agent-os/repo/scripts/update booted") end)
