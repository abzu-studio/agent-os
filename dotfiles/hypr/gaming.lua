-- Module "gaming": lowest input lag for games.

-- No mouse acceleration anywhere: 1:1 pointer movement
hl.config({ input = { accel_profile = "flat" } })

-- Windows games (Proton/Wine under XWayland): tear instead of waiting for vsync,
-- scanned out directly. Same game test as scripts/daynight: a Steam app or an .exe.
hl.window_rule({
    name      = "game-low-latency",
    match     = { class = "(?i)(^steam_app_\\d+$|\\.exe$)" },
    immediate = true,
    content   = "game",
})

-- Auto game mode: a game window that is (or goes) fullscreen starts scripts/gamemode,
-- which holds the performance profile and notifications until the game exits.
-- A game: content type "game" (set above, or by a native game itself).
local gamemode = os.getenv("HOME") .. "/.config/agent-os/repo/scripts/gamemode"
local function game_mode(w)
    if w and (w.fullscreen or 0) > 0 and w.content_type == "game" then
        local name = "'" .. (w.title or ""):gsub("'", "'\\''") .. "'"  -- shell-quoted
        hl.exec_cmd(string.format("%s %d %s", gamemode, w.pid, name))
    end
end
hl.on("window.open", game_mode)
hl.on("window.fullscreen", game_mode)
