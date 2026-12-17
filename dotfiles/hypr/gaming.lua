-- Module "gaming": lowest input lag for games.

-- No mouse acceleration anywhere: 1:1 pointer movement
hl.config({ input = { accel_profile = "flat" } })

-- Windows games (Proton/Wine under XWayland): tear instead of waiting for vsync,
-- scanned out directly. Same game test as scripts/daynight: a Steam app, a game another
-- launcher runs on Steam's Proton (steam_proton), or an .exe.
hl.window_rule({
    name      = "game-low-latency",
    match     = { class = "(?i)(^steam_app_\\d+$|^steam_proton$|\\.exe$)" },
    immediate = true,
    content   = "game",
})
-- Native Linux games Steam starts get the "game" tag (below): the same treatment.
hl.window_rule({ name = "game-tag-low-latency", match = { tag = "game" }, immediate = true })

-- Steam: its library tiles like any app; the friends list, settings and other dialogs float.
hl.window_rule({ name = "steam-dialogs", match = { class = "^steam$" }, float = true })
hl.window_rule({ name = "steam-library", match = { class = "^steam$", title = "^Steam$" }, tile = true })

-- A native Linux game Steam started: Steam gives every game it runs SteamGameId, never
-- itself (a window of its own class is the client).
local function steam_game(w)
    if not w.pid or w.pid <= 0 or w.class == "steam" or w.content_type == "game" then return false end
    local f = io.open("/proc/" .. w.pid .. "/environ", "rb")
    if not f then return false end
    local id = ("\0" .. (f:read("*a") or "")):match("%zSteamGameId=(%d+)%z")
    f:close()
    return id ~= nil and id ~= "0"
end

-- Auto game mode: a game window that is (or goes) fullscreen starts scripts/gamemode,
-- which holds the performance profile until the game exits.
-- A game: content type "game" (set above, or by a native game itself), or a Steam game.
local gamemode = os.getenv("HOME") .. "/.config/agent-os/repo/scripts/gamemode"
local function game_mode(w, opened)
    if not w then return end
    local steam = steam_game(w)
    if steam and opened then hl.dispatch(hl.dsp.window.tag({ tag = "+game", window = w })) end
    if (w.fullscreen or 0) > 0 and (steam or w.content_type == "game") then
        local name = "'" .. (w.title or ""):gsub("'", "'\\''") .. "'"  -- shell-quoted
        hl.exec_cmd(string.format("%s %d %s", gamemode, w.pid, name))
    end
end
hl.on("window.open", function(w) game_mode(w, true) end)
hl.on("window.fullscreen", game_mode)

-- Console screen (opt in per host): console_screen("desc:<monitor>") or a port name
-- makes that screen a couch console. Steam Big Picture fills it, at login and whenever
-- the screen connects; every game opens there full screen and focused, so a controller
-- drives it; when the last game closes, Big Picture fills the screen again. Steam's
-- Guide button raises Big Picture. No process of its own: only these Hyprland hooks.
function console_screen(output)
    local bp_title = "Steam Big Picture Mode"
    hl.workspace_rule({ workspace = "name:console", monitor = output, default = true, persistent = true })
    hl.window_rule({
        name       = "console-big-picture",
        match      = { class = "^steam$", title = "^" .. bp_title .. "$" },
        workspace  = "name:console",
        fullscreen = true,
    })

    local function windows_game(w)
        local c = (w.class or ""):lower()
        return c:match("^steam_app_%d+$") or c == "steam_proton" or c:match("%.exe$")
    end
    local games = {}  -- addresses of the games on the console screen
    hl.on("window.open", function(w)
        if not w or not (windows_game(w) or w.content_type == "game" or steam_game(w)) then return end
        games[w.address] = true
        if not (w.workspace and w.workspace.name == "console") then
            hl.dispatch(hl.dsp.window.move({ workspace = "name:console", window = w }))
        end
        hl.dispatch(hl.dsp.focus({ window = "address:" .. w.address }))
        hl.dispatch(hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = w }))
    end)
    hl.on("window.destroy", function(gone)
        if not (gone and games[gone.address]) then return end
        games[gone.address] = nil
        -- After Hyprland has picked its own next focus, so this one wins
        hl.timer(function()
            local bp
            for _, w in ipairs(hl.get_windows()) do
                if w.workspace and w.workspace.name == "console" then
                    if w.class == "steam" and w.title == bp_title then bp = w
                    elseif games[w.address] then return end
                end
            end
            if not bp then return end
            hl.dispatch(hl.dsp.focus({ window = "address:" .. bp.address }))
            hl.dispatch(hl.dsp.window.fullscreen({ mode = "fullscreen", action = "set", window = bp }))
        end, { timeout = 150, type = "oneshot" })
    end)

    hl.config({ misc = { focus_on_activate = true } })

    local function big_picture()
        hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/steam -gamepadui")
    end
    hl.on("hyprland.start", big_picture)
    hl.on("monitor.added", function(m)
        if m and (m.name == output or "desc:" .. (m.description or "") == output) then big_picture() end
    end)
end
