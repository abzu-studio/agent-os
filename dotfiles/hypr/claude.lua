-- Module "claude": Claude Code. Voice control (aosvoice) talks to it: hold and speak,
-- or tap to start and tap to stop. The press starts it; it exits a minute after the
-- last exchange.
local aosvoice = os.getenv("HOME") .. "/.local/bin/aosvoice "
hl.bind("SUPER + space", hl.dsp.exec_cmd(aosvoice .. "down"), { description = "Talk to Agent OS (hold, or tap twice)" })
hl.bind("SUPER + space", hl.dsp.exec_cmd(aosvoice .. "up"), { release = true, description = "Talk to Agent OS: release" })

-- Voice overlay: blur behind its caption card and chip (bottom strip only)
hl.layer_rule({
    name  = "aosvoice-blur",
    match = { namespace = "^aosvoice-panel$" },
    blur = true,
    ignore_alpha = 0.55,
})
