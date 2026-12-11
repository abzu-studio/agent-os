-- Laptop (detected: a system battery, scripts/hardware).

-- Lid closed while another screen is on: the built-in panel turns off and its
-- workspaces move to the other screens. Lid open: it comes back. With no other
-- screen, logind suspends as usual.
local function lid(closed)
    local panels, other = {}, false
    for _, m in ipairs(hl.get_monitors({ all = true })) do
        if m.name:match("^eDP") or m.name:match("^LVDS") or m.name:match("^DSI") then
            panels[#panels + 1] = m.name
        elseif m.enabled then
            other = true
        end
    end
    for _, p in ipairs(panels) do hl.monitor({ output = p, disabled = closed and other }) end
end
hl.bind("switch:on:Lid Switch",  function () lid(true) end,  { locked = true })
hl.bind("switch:off:Lid Switch", function () lid(false) end, { locked = true })
-- Started with the lid already closed (docked at boot).
hl.on("hyprland.start", function ()
    for _, n in ipairs({ "LID0", "LID", "LID1" }) do
        local f = io.open("/proc/acpi/button/lid/" .. n .. "/state")
        if f then
            local closed = f:read("a"):find("closed") ~= nil
            f:close()
            if closed then lid(true) end
            return
        end
    end
end)
