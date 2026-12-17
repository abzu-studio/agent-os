-- Ultrawide at its full refresh rate ("preferred" picks 100 Hz)
hl.monitor({
    output   = "DP-2",
    mode     = "3440x1440@165",
    position = "auto",
    scale    = 1.6,
    vrr      = 2,
})

-- The TV: a console screen (module "gaming"), 4K at 60 Hz over HDMI 2.1, with
-- variable refresh for games.
local tv = "desc:Hisense Electric Co. Ltd. HISENSE 0x616D0000"
hl.monitor({ output = tv, mode = "3840x2160@60", position = "auto", scale = 1, vrr = 2 })
if console_screen then console_screen(tv) end
