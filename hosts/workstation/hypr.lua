-- Ultrawide at its full refresh rate ("preferred" picks 100 Hz)
hl.monitor({
    output   = "DP-2",
    mode     = "3440x1440@165",
    position = "auto",
    scale    = 1.6,
    vrr      = 2,
})

-- The Hisense TV is a console screen: Steam Big Picture fills it, and every game
-- Steam starts opens there full screen and focused, so a controller drives it all.
local tv = "desc:Hisense Electric Co. Ltd. HISENSE 0x616D0000"

-- 1080p60: over this HDMI link the TV takes 4K only at 30 Hz, too laggy for games.
hl.monitor({ output = tv, mode = "1920x1080@60", position = "auto", scale = 1 })
hl.workspace_rule({ workspace = "name:tv", monitor = tv, default = true, persistent = true })

hl.window_rule({
    name       = "tv-bigpicture",
    match      = { class = "^steam$", title = "^Steam Big Picture Mode$" },
    workspace  = "name:tv",
    fullscreen = true,
})

-- A game: a Windows game (same test as the gaming module) or a native one Steam
-- started (Steam gives every game it runs SteamGameId, never itself).
local function is_game(w)
    local c = (w.class or ""):lower()
    if c:match("^steam_app_%d+$") or c == "steam_proton" or c:match("%.exe$") then return true end
    if not w.pid or w.pid <= 0 or c == "steam" then return false end
    local f = io.open("/proc/" .. w.pid .. "/environ", "rb")
    if not f then return false end
    local id = ("\0" .. (f:read("*a") or "")):match("%zSteamGameId=(%d+)%z")
    f:close()
    return id ~= nil and id ~= "0"
end
local games = {}  -- addresses of the games on the TV
hl.on("window.open", function(w)
    if not w or not is_game(w) then return end
    games[w.address] = true
    if not (w.workspace and w.workspace.name == "tv") then
        hl.dispatch(hl.dsp.window.move({ workspace = "name:tv", window = w }))
    end
    hl.dispatch(hl.dsp.focus({ window = "address:" .. w.address }))
    hl.dispatch(hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = w }))
end)

-- A game going full screen takes that from Big Picture: when the last game on the
-- TV closes, Big Picture fills the screen again and has the controller.
hl.on("window.destroy", function(gone)
    if not (gone and games[gone.address]) then return end
    games[gone.address] = nil
    -- After Hyprland has picked its own next focus, so this one wins
    hl.timer(function()
        local bp
        for _, w in ipairs(hl.get_windows()) do
            if w.workspace and w.workspace.name == "tv" then
                if w.class == "steam" and w.title == "Steam Big Picture Mode" then bp = w
                elseif games[w.address] then return end
            end
        end
        if not bp then return end
        hl.dispatch(hl.dsp.focus({ window = "address:" .. bp.address }))
        hl.dispatch(hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = bp }))
    end, { timeout = 150, type = "oneshot" })
end)

-- The controller's Steam button raises Steam: let that move focus to the TV.
hl.config({ misc = { focus_on_activate = true } })

-- Big Picture at login, and whenever the TV is switched on or plugged in
local function big_picture()
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/steam -gamepadui")
end
hl.on("hyprland.start", big_picture)
hl.on("monitor.added", function(m)
    if m and m.description == tv:sub(6) then big_picture() end
end)
