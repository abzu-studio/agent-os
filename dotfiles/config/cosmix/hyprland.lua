-- cosmix: Claude OS mixer. Add this block to ~/.config/hypr/hyprland.lua.
local cosmix = os.getenv("HOME") .. "/.local/bin/cosmix"

-- Re-apply faders, mutes and routes at login (exits once done).
hl.on("hyprland.start", function()
    hl.exec_cmd(cosmix .. " --restore")
end)

-- SUPER + SHIFT + M opens the mixer, or closes it when it is open.
hl.bind(mainMod .. " + SHIFT + M", hl.dsp.exec_cmd("pkill -x cosmix || " .. cosmix), { description = "Audio mixer" })

-- Blur the desktop behind the panel, not behind its transparent shadow margin.
hl.layer_rule({
    name  = "cosmix-blur",
    match = { namespace = "^cosmix$" },
    blur = true,
    ignore_alpha = 0.5,
})
