-- Module "gaming": lowest input lag for games.

-- No mouse acceleration anywhere: 1:1 pointer movement
hl.config({ input = { accel_profile = "flat" } })

-- Fortnite (Proton/XWayland): tear instead of waiting for vsync, scanned out directly
hl.window_rule({
    name      = "fortnite-low-latency",
    match     = { class = "(?i)^fortniteclient" },
    immediate = true,
    content   = "game",
})
