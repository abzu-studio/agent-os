-- Module "lens": Hyprland's own glass lens (blur variant "acrylic") behind every
-- blurred layer. The edge bends what is behind, splits its colours and catches the
-- light; square, because rounding is 0. The variant is global: the aoslive cards
-- thin their tint while it is on, the bar and panels keep theirs.
-- Cost (RTX 3070, 3440x1440@165): none on a still screen; +1.2% Hyprland CPU over
-- plain blur while video plays behind a card. Off: drop "lens" from MODULES.
-- Skipped on a Hyprland without the acrylic keys, so an older one never errors.
if hl.get_config("decoration.blur.acrylic.refraction") ~= nil then
    hl.config({
        decoration = {
            blur = {
                variant = "acrylic",
                acrylic = { refraction = 24, bulb = 48, aberration = 0.04, clarity = 0.1 },
            },
        },
    })
end
