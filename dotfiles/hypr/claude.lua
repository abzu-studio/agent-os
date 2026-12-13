-- Module "claude": Claude Code. Voice control (scope) talks to it: hold and speak,
-- or tap to start and tap to stop. The press starts it; it exits a minute after the
-- last exchange.
local scope = os.getenv("HOME") .. "/.local/bin/scope "
hl.bind("SUPER + space", hl.dsp.exec_cmd(scope .. "down"), { description = "Talk to Agent OS (hold, or tap twice)" })
hl.bind("SUPER + space", hl.dsp.exec_cmd(scope .. "up"), { release = true, description = "Talk to Agent OS: release" })

-- Voice's Scope covers the whole desktop: it dissolves in and out, in place.
hl.layer_rule({
    name  = "scope-fade",
    match = { namespace = "^scope" },
    animation = "fade",
})

-- Voice is the one surface with its own look: the desktop falls out of focus under
-- its veil, except the windows it lifts (their veil is thinner than ignore_alpha).
-- scope leaves by taking its veil under this same 0.1 from the middle of the
-- screen outwards, so the blur clears with it; keep the two in step (leave in
-- its ui.rs).
-- Nothing else asks for blur, so its passes run only while voice is open.
hl.config({ decoration = { blur = { enabled = true, size = 9, passes = 3, noise = 0.03 } } })
hl.layer_rule({
    name  = "scope-glass",
    match = { namespace = "^scope$" },
    blur = true,
    ignore_alpha = 0.1,
})
