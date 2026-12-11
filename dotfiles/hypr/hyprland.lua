-- Agent OS Hyprland config (Lua). Hardware, module and host layers load at the end.

------------------
---- MONITORS ----
------------------

-- See https://wiki.hypr.land/configuring/core/monitors/
hl.monitor({
    output   = "",
    mode     = "preferred",
    position = "auto",
    scale    = "auto",
})

-- Every screen at its native resolution and fastest refresh rate: "preferred" is the
-- EDID's pick, often 60 Hz (or 100 on some 165 Hz monitors). New screens go to the
-- right of the others. A screen with its own block keeps it: Settings > Display
-- writes one to hosts/<name>/hypr.lua, which loads at the end of this file.
local own, monitor = {}, hl.monitor
hl.monitor = function(rule)
    own[rule.output] = true
    monitor(rule)
end
local function fastest(m)
    if own[m.name] or own["desc:" .. m.description] then return end
    local w, h, hz = nil, nil, 0
    for _, x in ipairs(m.available_modes) do
        if x.preferred then w, h = x.width, x.height end
    end
    for _, x in ipairs(m.available_modes) do
        if x.width == w and x.height == h and x.refresh_rate > hz then hz = x.refresh_rate end
    end
    if hz > 0 then
        monitor({ output = m.name, mode = string.format("%dx%d@%.3f", w, h, hz), position = "auto", scale = "auto" })
    end
end


---------------------
---- MY PROGRAMS ----
---------------------

-- Set programs that you use
local terminal    = "kitty"
local fileManager = "dolphin"
-- Command palette (aospal): apps, windows, settings, keybinds, files, ask Claude.
-- A second press closes it. "apps" opens it on the Apps filter.
local palette     = "pkill -x aospal || " .. os.getenv("HOME") .. "/.local/bin/aospal"


-------------------
---- AUTOSTART ----
-------------------

-- See https://wiki.hypr.land/configuring/core/autostart/

-- Polkit agent: password prompts for GUI apps (1Password unlock, udisks, ...)
hl.on("hyprland.start", function ()
    hl.exec_cmd("/usr/lib/polkit-kde-authentication-agent-1")
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aosbar")
    -- Live activities: floating now-playing cards; idle on D-Bus until something plays
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aoslive")
    -- Wallpaper listing the live keybinds; redraws itself on config reload
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/keywall")
    -- Mixer: re-apply faders, mutes and routes, then exit
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aosmix --restore")
    -- Idle: lock, then screens off (dotfiles/hypr/hypridle.conf); ~4 MB, asleep until idle
    hl.exec_cmd("hypridle")
    -- Clipboard history: wl-paste sleeps on Wayland and runs aosclip once per copy
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aosclip watch")
    -- Night light (Settings > Display): holds the colour transform; exits at once when off
    hl.exec_cmd(os.getenv("HOME") .. "/.local/bin/aosdisplay night")
    -- Booted from a snapshot (scripts/snapshots): offer to keep it. Exits at once otherwise.
    hl.exec_cmd("command -v limine-snapper-restore >/dev/null && limine-snapper-restore --notify")
end)


-------------------------------
---- ENVIRONMENT VARIABLES ----
-------------------------------

-- See https://wiki.hypr.land/configuring/core/environment-variables/

hl.env("XCURSOR_SIZE", "24")
hl.env("HYPRCURSOR_SIZE", "24")
-- ly's PATH lacks ~/.local/bin; without it the palette hides .desktop entries whose
-- Exec lives there (cargo-installed tools, claude). Guarded: reloads re-run this.
local bin = os.getenv("HOME") .. "/.local/bin"
if not (":" .. os.getenv("PATH") .. ":"):find(":" .. bin .. ":", 1, true) then
    hl.env("PATH", bin .. ":" .. os.getenv("PATH"))
end


-----------------------
---- LOOK AND FEEL ----
-----------------------

-- Refer to https://wiki.hypr.land/configuring/core/config-options/
hl.config({
    general = {
        -- Minimal and seamless: tight gaps, no borders (design rule: no outlines).
        -- The focused window is told apart by its soft shadow (decoration.shadow).
        gaps_in  = 4,
        gaps_out = 8,

        border_size = 0,

        -- Drag any window edge or corner (no modifier) to resize it; tiled
        -- neighbours give way. Borders are 0px, so the invisible grab zone is
        -- the gap plus a few px past the edge; the cursor turns into a resize arrow there.
        resize_on_border = true,
        extend_border_grab_area = 10,

        -- Lets windows with the "immediate" rule (games, below) skip vsync: lowest input lag
        allow_tearing = true,

        layout = "dwindle",
    },

    decoration = {
        rounding = 0, -- square corners everywhere (design rule: no rounded corners)

        -- Change transparency of focused and unfocused windows
        active_opacity   = 1.0,
        inactive_opacity = 1.0,

        -- The focus cue: a wide soft shadow under the focused window only.
        shadow = {
            enabled        = true,
            range          = 24,
            render_power   = 3,
            color          = 0x66000000,
            color_inactive = 0x00000000,
        },

        blur = {
            enabled   = true,
            size      = 3,
            passes    = 1,
            vibrancy  = 0.1696,
        },
    },

    animations = {
        enabled = true,
    },
})

-- Default curves and animations, see https://wiki.hypr.land/configuring/core/animations/
hl.curve("easeOutQuint",   { type = "bezier", points = { {0.23, 1},    {0.32, 1}    } })
hl.curve("easeInOutCubic", { type = "bezier", points = { {0.65, 0.05}, {0.36, 1}    } })
hl.curve("linear",         { type = "bezier", points = { {0, 0},       {1, 1}       } })
hl.curve("almostLinear",   { type = "bezier", points = { {0.5, 0.5},   {0.75, 1}    } })
hl.curve("quick",          { type = "bezier", points = { {0.15, 0},    {0.1, 1}     } })

-- Default springs
hl.curve("easy",           { type = "spring", mass = 1, stiffness = 238.1191, damping = 24.21279333 })
-- Liquid glass: a quick spring with a little bounce (damping ratio ~0.8), the
-- feel of the aosglass controls (aosglass::MOVE), for everything that opens or moves.
hl.curve("glass",          { type = "spring", mass = 1, stiffness = 420,      damping = 33 })

-- Open and close swell like glass (popin + spring); moves and resizes keep
-- Hyprland's default curve (no overshoot); nothing lingers.
hl.animation({ leaf = "global",        enabled = true,  speed = 10,   bezier = "default" })
hl.animation({ leaf = "border",        enabled = false })
hl.animation({ leaf = "windows",       enabled = true,  speed = 4.79, bezier = "easeOutQuint" })
hl.animation({ leaf = "windowsIn",     enabled = true,  speed = 5,    spring = "glass",        style = "popin 92%" })
hl.animation({ leaf = "windowsOut",    enabled = true,  speed = 2.2,  bezier = "easeOutQuint", style = "popin 96%" })
hl.animation({ leaf = "fadeIn",        enabled = true,  speed = 2.2,  bezier = "easeOutQuint" })
hl.animation({ leaf = "fadeOut",       enabled = true,  speed = 1.8,  bezier = "easeOutQuint" })
hl.animation({ leaf = "fade",          enabled = true,  speed = 3.03, bezier = "quick" })
hl.animation({ leaf = "layers",        enabled = true,  speed = 5,    spring = "glass" })
hl.animation({ leaf = "layersIn",      enabled = true,  speed = 5,    spring = "glass",        style = "popin 94%" })
hl.animation({ leaf = "layersOut",     enabled = true,  speed = 2.2,  bezier = "easeOutQuint", style = "popin 97%" })
hl.animation({ leaf = "fadeLayersIn",  enabled = true,  speed = 2.2,  bezier = "easeOutQuint" })
hl.animation({ leaf = "fadeLayersOut", enabled = true,  speed = 1.8,  bezier = "easeOutQuint" })
hl.animation({ leaf = "workspaces",    enabled = true,  speed = 5,    spring = "glass",        style = "slidefade 6%" })
hl.animation({ leaf = "zoomFactor",    enabled = true,  speed = 7,    bezier = "quick" })


-- Window groups: square tabs too
hl.config({
    group = {
        groupbar = { rounding = 0, gradient_rounding = 0 },
    },
})

-- See https://wiki.hypr.land/configuring/layouts/dwindle-layout/ for more
hl.config({
    dwindle = {
        preserve_split = true, -- a split keeps its direction when windows close
    },
})

----------------
----  MISC  ----
----------------

hl.config({
    misc = {
        -- keywall draws the wallpaper, so skip rendering Hyprland's own
        force_default_wallpaper = 0,
        disable_hyprland_logo   = true,
        -- Adaptive sync (FreeSync/G-Sync Compatible) only for fullscreen apps such as
        -- games: smooth frame pacing under the 165 Hz cap, no desktop flicker. 0 = off.
        vrr = 2,
        -- If the lock screen ever crashes, the session stays locked and a fresh
        -- hyprlock can take it over.
        allow_session_lock_restore = true,
    },
    -- Scan fullscreen "game" windows straight out, skipping composition
    render = { direct_scanout = 2 },
})


----------------
---- LAYERS ----
----------------

hl.config({
    layers = {
        allow_new_top_layers_over_existing_fullscreen = true, -- Set to false to make newly mapped top layers render below existing covering fullscreen window
    },
})


---------------
---- INPUT ----
---------------

hl.config({
    input = {
        kb_layout  = "us",

        follow_mouse = 1,

        sensitivity = 0, -- -1.0 - 1.0, 0 means no modification.

        touchpad = {
            natural_scroll = false,
        },
    },
})

hl.gesture({
    fingers = 3,
    direction = "horizontal",
    action = "workspace"
})

---------------------
---- KEYBINDINGS ----
---------------------

local mainMod = "SUPER" -- Sets "Windows" key as main modifier

-- Binds: https://wiki.hypr.land/configuring/core/binds/
hl.bind(mainMod .. " + Q", hl.dsp.exec_cmd(terminal), { description = "Open terminal" })
hl.bind(mainMod .. " + C", hl.dsp.window.close(), { description = "Close window" })
hl.bind(mainMod .. " + M", hl.dsp.exec_cmd("command -v hyprshutdown >/dev/null 2>&1 && hyprshutdown || hyprctl dispatch 'hl.dsp.exit()'"), { description = "Exit Hyprland" })
hl.bind(mainMod .. " + E", hl.dsp.exec_cmd(fileManager), { description = "Open file manager" })
hl.bind(mainMod .. " + V", hl.dsp.window.float({ action = "toggle" }), { description = "Toggle floating" })
hl.bind(mainMod .. " + F", hl.dsp.window.fullscreen({ mode = "fullscreen", action = "toggle" }), { description = "Toggle fullscreen" })
hl.bind(mainMod .. " + R", hl.dsp.exec_cmd(palette .. " apps"), { description = "App launcher" })
hl.bind(mainMod .. " + K", hl.dsp.exec_cmd(palette), { description = "Command palette" })
hl.bind(mainMod .. " + P", hl.dsp.window.pseudo(), { description = "Toggle pseudo-tile" })
hl.bind(mainMod .. " + J", hl.dsp.layout("togglesplit"), { description = "Toggle split direction" })    -- dwindle only

-- Aspect ratio: each press floats the window at the next ratio, as large as the
-- monitor's free area allows and centred, whatever the monitor's own shape; after
-- the last ratio it tiles again. Read from the live monitor, nothing hardcoded.
local ratios, ratioOf = { 16 / 9, 4 / 3, 21 / 9, 32 / 9 }, {}
hl.bind(mainMod .. " + W", function()
    local w = hl.get_active_window()
    if not w then return end
    local i = w.floating and ratioOf[w.address] or 0
    i = i % (#ratios + 1) + 1
    if i > #ratios then
        ratioOf[w.address] = nil
        return hl.dispatch(hl.dsp.window.float({ action = "toggle" }))
    end
    ratioOf[w.address] = i
    if not w.floating then hl.dispatch(hl.dsp.window.float({ action = "toggle" })) end
    local m, g, r = w.monitor, hl.get_config("general.gaps_out"), ratios[i]
    local aw = m.width / m.scale - m.reserved.left - m.reserved.right - g.left - g.right
    local ah = m.height / m.scale - m.reserved.top - m.reserved.bottom - g.top - g.bottom
    local cw, ch = math.min(aw, ah * r), math.min(ah, aw / r)
    hl.dispatch(hl.dsp.window.resize({ x = math.floor(cw), y = math.floor(ch) }))
    hl.dispatch(hl.dsp.window.center())
end, { description = "Cycle window aspect ratio" })

-- Keybind cheatsheet (agent-os/scripts/keybinds): press again or Esc to close
hl.bind(mainMod .. " + H", hl.dsp.exec_cmd(os.getenv("HOME") .. "/.config/agent-os/repo/scripts/keybinds"), { description = "Show keybinds cheatsheet" })


-- Theme picker (agent-os/scripts/theme)
hl.bind(mainMod .. " + CTRL + T", hl.dsp.exec_cmd(os.getenv("HOME") .. "/.config/agent-os/repo/scripts/theme"), { description = "Pick theme" })
-- Light/dark by hand, held until the next scheduled switch (scripts/daynight)
hl.bind(mainMod .. " + SHIFT + T", hl.dsp.exec_cmd(os.getenv("HOME") .. "/.config/agent-os/repo/scripts/daynight toggle"), { description = "Light / dark mode" })
-- Wallpaper: Depth or the keybinds (keywall redraws when the choice changes)
hl.bind(mainMod .. " + SHIFT + W", hl.dsp.exec_cmd(os.getenv("HOME") .. "/.local/bin/keywall toggle"), { description = "Switch wallpaper: Depth / keybinds" })

-- Voice (agent-os/tools/crates/aosvoice): hold and speak, or tap to start and tap to stop.
-- The press starts it; it exits a minute after the last exchange.
local aosvoice = os.getenv("HOME") .. "/.local/bin/aosvoice "
hl.bind(mainMod .. " + space", hl.dsp.exec_cmd(aosvoice .. "down"), { description = "Talk to Agent OS (hold, or tap twice)" })
hl.bind(mainMod .. " + space", hl.dsp.exec_cmd(aosvoice .. "up"), { release = true, description = "Talk to Agent OS: release" })

-- Settings (agent-os/tools/crates/aosset): display, sound, network, theme, modules
hl.bind(mainMod .. " + I", hl.dsp.exec_cmd("pkill -x aosset || " .. os.getenv("HOME") .. "/.local/bin/aosset"), { description = "Settings" })

-- Lock screen (themes/templates/hyprlock.conf); hypridle locks on its own after 5 minutes
local lock = "pidof hyprlock || hyprlock"
hl.bind(mainMod .. " + L", hl.dsp.exec_cmd(lock), { description = "Lock screen" })

-- Claude desktop app
hl.bind(mainMod .. " + A", hl.dsp.exec_cmd("claude-desktop"), { description = "Open Claude" })

-- Modules: one shared workspace (name:modules) where module apps sit side by
-- side like a dashboard, left to right in this order, each column as wide as
-- its weight's share of the screen. A small layout of our own places them on
-- every change, so the row always fills the screen in the same order, whichever
-- module started first, closed or restarted; any other window gets weight 1 at
-- the end. Super+` goes there; arriving starts any module that isn't running.
-- Modules open there silently, so a restart never pulls you away.
local modules, rank = { { "aosmix", 2 }, { "aostop", 1 }, { "aosblue", 1 }, { "aostalk", 1 } }, {}
for i, m in ipairs(modules) do rank[m[1]] = i end
hl.layout.register("modules", {
    recalculate = function(ctx)
        local cols, total = {}, 0
        for _, t in ipairs(ctx.targets) do
            local i = rank[t.window and t.window.class]
            cols[#cols + 1] = { t = t, r = i or #modules + t.index, w = i and modules[i][2] or 1 }
            total = total + cols[#cols].w
        end
        table.sort(cols, function(a, b) return a.r < b.r end)
        local a, x = ctx.area, ctx.area.x
        for _, c in ipairs(cols) do
            local w = a.w * c.w / total
            c.t:place({ x = x, y = a.y, w = w, h = a.h })
            x = x + w
        end
    end,
})
hl.workspace_rule({ workspace = "name:modules", layout = "lua:modules" })
for _, m in ipairs(modules) do
    hl.window_rule({ name = m[1], match = { class = "^" .. m[1] .. "$" }, workspace = "name:modules silent", no_shadow = true })
end
hl.bind(mainMod .. " + grave", hl.dsp.focus({ workspace = "name:modules" }), { description = "Modules" })
hl.on("workspace.active", function(ws)
    if ws.name ~= "modules" then return end
    for _, m in ipairs(modules) do
        hl.exec_cmd("pgrep -x " .. m[1] .. " >/dev/null || " .. os.getenv("HOME") .. "/.local/bin/" .. m[1])
    end
end)

-- Session restore: apps come back after a logout or reboot, each on its workspace,
-- floating ones at their place and size. The list (~/.config/agent-os/session: workspace,
-- floating, position, size, command line) is written here in Lua, no extra process: when
-- a window opens or changes workspace, and at shutdown. Games and modules are left out
-- (modules return with their workspace). Settings > Session turns it off (session-off).
local aos = os.getenv("HOME") .. "/.config/agent-os/"
local function exists(p) local f = io.open(p) if f then f:close() end return f ~= nil end
local function saveSession(atExit)
    if exists(aos .. "session-off") then return end
    local out, seen = {}, {}
    for _, w in ipairs(hl.get_windows()) do
        local ws, c = w.workspace, w.class or ""
        if ws and ws.name ~= "modules" and not seen[w.pid] and not rank[c]
            and not c:match("%.exe$") and not c:match("^steam_app_") then
            seen[w.pid] = true
            local f, args = io.open("/proc/" .. w.pid .. "/cmdline", "rb"), {}
            local cmd, word = f and f:read("a") or "", "([^%z]*)%z"
            -- One argument only: Chromium browsers rewrite their command line as a
            -- single space-separated string, so split that on spaces.
            if not cmd:find("%z[^%z]") then cmd, word = cmd:gsub("%z", " "), "(%S+)" end
            -- Links it was opened with are left out: a browser restores its own tabs.
            for a in cmd:gmatch(word) do
                if not a:match("^%a[%w+.-]*://") then args[#args + 1] = "'" .. a:gsub("'", "'\\''") .. "'" end
            end
            if f then f:close() end
            if #args > 0 then
                out[#out + 1] = table.concat({ ws.name, w.floating and 1 or 0, w.at.x .. " " .. w.at.y,
                    w.size.x .. " " .. w.size.y, table.concat(args, " ") }, "\t")
            end
        end
    end
    -- A shutdown that closed every window first (hyprshutdown) keeps the last list.
    if atExit and #out == 0 then return end
    local f = io.open(aos .. "session", "w")
    if f then f:write(table.concat(out, "\n"), "\n") f:close() end
end
hl.on("window.open", function() saveSession(false) end)
hl.on("window.move_to_workspace", function() saveSession(false) end)
hl.on("hyprland.shutdown", function() saveSession(true) end)
hl.on("hyprland.start", function()
    local f = not exists(aos .. "session-off") and io.open(aos .. "session")
    if not f then return end
    for l in f:lines() do
        local ws, fl, at, size, cmd = l:match("^([^\t]+)\t(%d)\t([^\t]+)\t([^\t]+)\t(.+)$")
        if cmd then
            local rule = { workspace = ws .. " silent" }
            if fl == "1" then rule.float, rule.move, rule.size = true, at, size end
            hl.exec_cmd(cmd, rule)
        end
    end
    f:close()
end)

-- Move focus with mainMod + arrow keys
hl.bind(mainMod .. " + left",  hl.dsp.focus({ direction = "left" }),  { description = "Focus left" })
hl.bind(mainMod .. " + right", hl.dsp.focus({ direction = "right" }), { description = "Focus right" })
hl.bind(mainMod .. " + up",    hl.dsp.focus({ direction = "up" }),    { description = "Focus up" })
hl.bind(mainMod .. " + down",  hl.dsp.focus({ direction = "down" }),  { description = "Focus down" })

-- Switch workspaces with mainMod + [0-9]
-- Move active window to a workspace with mainMod + SHIFT + [0-9]
for i = 1, 10 do
    local key = i % 10 -- 10 maps to key 0
    hl.bind(mainMod .. " + " .. key,             hl.dsp.focus({ workspace = i}), { description = "Go to workspace " .. i })
    hl.bind(mainMod .. " + SHIFT + " .. key,     hl.dsp.window.move({ workspace = i }), { description = "Move window to workspace " .. i })
end

-- Scratchpad (special workspace)
hl.bind(mainMod .. " + S",         hl.dsp.workspace.toggle_special("magic"), { description = "Toggle scratchpad" })
hl.bind(mainMod .. " + SHIFT + S", hl.dsp.window.move({ workspace = "special:magic" }), { description = "Move window to scratchpad" })

-- Scroll through existing workspaces with mainMod + scroll
hl.bind(mainMod .. " + mouse_down", hl.dsp.focus({ workspace = "e+1" }), { description = "Next workspace" })
hl.bind(mainMod .. " + mouse_up",   hl.dsp.focus({ workspace = "e-1" }), { description = "Previous workspace" })

-- Move/resize windows with mainMod + LMB/RMB and dragging
hl.bind(mainMod .. " + mouse:272", hl.dsp.window.drag(),   { mouse = true, description = "Drag window" })
hl.bind(mainMod .. " + mouse:273", hl.dsp.window.resize(), { mouse = true, description = "Resize window" })

-- Clipboard and screenshots (aosclip): saved to Pictures/Screenshots and copied
local clip = os.getenv("HOME") .. "/.local/bin/aosclip "
hl.bind(mainMod .. " + CTRL + V", hl.dsp.exec_cmd(clip .. "pick"),        { description = "Clipboard history" })
hl.bind("Print",                  hl.dsp.exec_cmd(clip .. "shot"),        { description = "Screenshot a region" })
hl.bind("SHIFT + Print",          hl.dsp.exec_cmd(clip .. "shot screen"), { description = "Screenshot the screen" })
hl.bind("CTRL + Print",           hl.dsp.exec_cmd(clip .. "ocr"),         { description = "Copy the text in a region" })
hl.bind(mainMod .. " + Print",    hl.dsp.exec_cmd(clip .. "ask"),         { description = "Ask Claude about a region" })

-- Brightness keys: every screen, a laptop panel through logind and a monitor over DDC/CI
local display = os.getenv("HOME") .. "/.local/bin/aosdisplay "
hl.bind("XF86MonBrightnessUp",   hl.dsp.exec_cmd(display .. "bright +5"), { locked = true, repeating = true, description = "Brightness up" })
hl.bind("XF86MonBrightnessDown", hl.dsp.exec_cmd(display .. "bright -5"), { locked = true, repeating = true, description = "Brightness down" })

-- Multimedia keys for volume
hl.bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd("wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%+"), { locked = true, repeating = true , description = "Volume up" })
hl.bind("XF86AudioLowerVolume", hl.dsp.exec_cmd("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"),      { locked = true, repeating = true , description = "Volume down" })
hl.bind("XF86AudioMute",        hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"),     { locked = true, repeating = true , description = "Mute audio" })
hl.bind("XF86AudioMicMute",     hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"),   { locked = true, repeating = true , description = "Mute mic" })

-- Media keys drive the player on the top live-activity card (aoslive), phones over Bluetooth included
local live = os.getenv("HOME") .. "/.local/bin/aoslive "
hl.bind("XF86AudioNext",  hl.dsp.exec_cmd(live .. "next"),       { locked = true , description = "Next track" })
hl.bind("XF86AudioPause", hl.dsp.exec_cmd(live .. "play-pause"), { locked = true , description = "Play / pause" })
hl.bind("XF86AudioPlay",  hl.dsp.exec_cmd(live .. "play-pause"), { locked = true , description = "Play / pause" })
hl.bind("XF86AudioPrev",  hl.dsp.exec_cmd(live .. "previous"),   { locked = true , description = "Previous track" })
hl.bind(mainMod .. " + N", hl.dsp.exec_cmd(live .. "center"), { description = "Notification center" })


--------------------------------
---- WINDOWS AND WORKSPACES ----
--------------------------------

-- See https://wiki.hypr.land/configuring/core/rules/

-- Window rules

hl.window_rule({
    -- Apps can't maximize themselves: tiling decides window sizes.
    name  = "suppress-maximize-events",
    match = { class = ".*" },

    suppress_event = "maximize",
})

-- No lock or screen-off under a fullscreen window: games, videos, presentations
hl.window_rule({
    name  = "idle-fullscreen",
    match = { class = ".*" },

    idle_inhibit = "fullscreen",
})

hl.window_rule({
    -- Fix some dragging issues with XWayland
    name  = "fix-xwayland-drags",
    match = {
        class      = "^$",
        title      = "^$",
        xwayland   = true,
        float      = true,
        fullscreen = false,
        pin        = false,
    },

    no_focus = true,
})

-- The bar (aosbar): glass needs the blur behind it too
hl.layer_rule({
    name  = "aosbar-blur",
    match = { namespace = "^aosbar$" },
    blur = true,
    ignore_alpha = 0.5,
})

-- Live activity cards (aoslive: now playing, notifications, Claude sessions): blur behind them
hl.layer_rule({
    name  = "aoslive-blur",
    match = { namespace = "^aoslive$" },
    blur = true,
    ignore_alpha = 0.5,
})

-- Voice overlay (aosvoice): blur behind its caption card and chip (bottom strip only)
hl.layer_rule({
    name  = "aosvoice-blur",
    match = { namespace = "^aosvoice-panel$" },
    blur = true,
    ignore_alpha = 0.55,
})

-- The palette and wofi menus are glass too
hl.layer_rule({
    name  = "menu-blur",
    match = { namespace = "^(aospal|wofi)$" },
    blur = true,
    ignore_alpha = 0.3,
})


------------------
----- LAYERS -----
------------------

-- Detected hardware, opted-in modules and this host, in that order: install.sh
-- lists the Lua file of each active layer (dotfiles/hypr/<layer>.lua, hosts/<name>/hypr.lua).
local layers = io.open(os.getenv("HOME") .. "/.config/agent-os/hypr-layers")
if layers then
    for f in layers:lines() do dofile(f) end
    layers:close()
end

-- After the host's own monitor blocks: the rest of the screens at their fastest
-- (see MONITORS), now and as they are plugged in.
for _, m in ipairs(hl.get_monitors()) do fastest(m) end
hl.on("monitor.added", fastest)
