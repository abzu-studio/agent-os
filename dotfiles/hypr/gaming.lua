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
