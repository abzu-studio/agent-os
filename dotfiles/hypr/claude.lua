-- Module "claude": Claude Code. Voice control (scope) talks to it: hold and speak,
-- or tap to start and tap to stop. The press starts it; it exits a minute after the
-- last exchange.
local scope = os.getenv("HOME") .. "/.local/bin/scope "
hl.bind("SUPER + space", hl.dsp.exec_cmd(scope .. "down"), { description = "Talk to Agent OS (hold, or tap twice)" })
hl.bind("SUPER + space", hl.dsp.exec_cmd(scope .. "up"), { release = true, description = "Talk to Agent OS: release" })

-- Voice overlay: blur behind its caption card and chip (bottom strip only)
hl.layer_rule({
    name  = "scope-blur",
    match = { namespace = "^scope-panel$" },
    blur = true,
    ignore_alpha = 0.55,
})
