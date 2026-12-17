-- Ultrawide at its full refresh rate ("preferred" picks 100 Hz)
hl.monitor({
    output   = "DP-2",
    mode     = "3440x1440@165",
    position = "auto",
    scale    = 1.6,
    vrr      = 2,
})

-- The TV: a console screen (module "gaming"), at 1080p60 since this HDMI link
-- takes 4K only at 30 Hz.
local tv = "desc:Hisense Electric Co. Ltd. HISENSE 0x616D0000"
hl.monitor({ output = tv, mode = "1920x1080@60", position = "auto", scale = 1 })
if console_screen then console_screen(tv) end
