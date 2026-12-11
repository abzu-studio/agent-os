-- Module "welcome": the first-run setup (`aosset welcome`) opens at login until it is
-- finished or skipped, which leaves ~/.config/agent-os/welcome-done. After that this
-- only checks the file: no process starts.
local done = io.open(os.getenv("HOME") .. "/.config/agent-os/welcome-done")
if done then
    done:close()
else
    hl.on("hyprland.start", function()
        hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aosset welcome", { float = true, size = "960 680", center = true })
    end)
end
