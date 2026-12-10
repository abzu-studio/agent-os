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
