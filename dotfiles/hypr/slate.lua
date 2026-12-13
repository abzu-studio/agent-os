-- Module "slate": a desktop of files, folders and app shortcuts on every empty
-- workspace (tools/crates/slate), and free workspaces where windows float.
hl.on("hyprland.start", function()
    -- Asleep until the Desktop folder changes or it is clicked
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/slate")
end)

-- Free workspaces: every window on one floats, as on a stacking desktop (drag with
-- Super+left button, resize with Super+right). Kept by name in ~/.config/slate/free;
-- Super+Shift+V, the desktop's menu or the companion app switch the one shown.
local file = os.getenv("HOME") .. "/.config/slate/free"
local free, ours = {}, {}
local f = io.open(file)
if f then
    for l in f:lines() do if l ~= "" then free[l] = true end end
    f:close()
end
local function float(w, on)
    -- Only windows floated here go back to tiles: one floated by hand stays.
    if on and not w.floating then ours[w.address] = true
    elseif on or not ours[w.address] then return end
    if not on then ours[w.address] = nil end
    hl.dispatch(hl.dsp.window.float({ action = on and "set" or "unset", window = w }))
end
Slate = {}
-- Free the workspace named `name` (the active one without), or tile it again. One
-- that doesn't exist yet is kept by name: its windows float as they open.
function Slate.toggle(name)
    local ws
    if name then ws = hl.get_workspace(name) else ws = hl.get_active_workspace() end
    if ws and ws.special or not (ws or name) then return end
    name = ws and ws.name or name
    local on = not free[name]
    free[name] = on or nil
    local o = io.open(file, "w")
    if o then
        for n in pairs(free) do o:write(n, "\n") end
        o:close()
    end
    for _, w in ipairs(ws and hl.get_workspace_windows(ws) or {}) do float(w, on) end
    hl.notification.create({ text = "Workspace " .. name .. (on and ": windows float" or ": windows tile"), timeout = 1500 })
end
hl.on("window.open", function(w)
    if w.workspace and free[w.workspace.name] then float(w, true) end
end)
hl.on("window.move_to_workspace", function(w, ws)
    float(w, free[ws.name] == true)
end)
hl.on("window.close", function(w) ours[w.address] = nil end)
hl.bind("SUPER + SHIFT + V", function() Slate.toggle() end, { description = "Free windows on this workspace, or tile them" })
hl.bind("SUPER + D", hl.dsp.focus({ workspace = "empty" }), { description = "Desktop: an empty workspace" })
