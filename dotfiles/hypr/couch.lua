-- Module "couch": a TV (or any screen you pick) as a game console you play from the sofa
-- with a controller alone. Steam Big Picture opens on it at login and whenever it is
-- plugged in, stays there fullscreen, and a game started while Big Picture is open
-- (from it, or from the companion app) opens fullscreen on the same screen.
-- Steam Input drives Big Picture and every game from the controller; nothing here runs
-- between events.

-- The couch screen: `couch_screen` from the host's hypr.lua ("HDMI-A-1" or
-- "desc:<make model serial>", as `hyprctl monitors` prints them), else the first HDMI
-- output: TVs connect over HDMI, desktop monitors mostly over DisplayPort.
local function screen()
    local want = rawget(_G, "couch_screen")
    for _, m in ipairs(hl.get_monitors()) do
        if want then
            if m.name == want or "desc:" .. (m.description or "") == want then return m end
        elseif m.name:match("^HDMI") then
            return m
        end
    end
end

local steam = os.getenv("HOME") .. "/.local/bin/steam"
local function has_steam()
    local f = io.open(steam)
    if f then f:close() end
    return f ~= nil
end

-- Big Picture's own window (Steam's X11 window with this title); the desktop client
-- keeps the plain "Steam" title.
local function big_picture(w)
    return w and w.class == "steam" and (w.title or ""):match("^Steam Big Picture Mode") ~= nil
end
local function open_big_picture()
    for _, w in ipairs(hl.get_windows({ class = "^steam$" })) do
        if big_picture(w) then return w end
    end
end

-- Everything for the couch lives on one named workspace, placed on the couch screen.
local ws = "name:couch"
local function place()
    local m = screen()
    if m then hl.dispatch(hl.dsp.workspace.move({ workspace = ws, monitor = m.name })) end
    return m
end

-- Move a window to the couch, fullscreen, and give it the focus: games read the
-- controller only while focused.
local function to_couch(w)
    hl.dispatch(hl.dsp.focus({ window = "address:" .. w.address }))
    hl.dispatch(hl.dsp.window.move({ workspace = ws }))
    place()
    hl.dispatch(hl.dsp.window.fullscreen({ action = "set", window = "address:" .. w.address }))
    hl.dispatch(hl.dsp.focus({ window = "address:" .. w.address }))
end

-- A game Steam started: Steam gives every game it runs SteamGameId, never itself
-- (the gaming module's test), plus the classes of its game-low-latency rule.
local function game(w)
    local c = w.class or ""
    if c == "steam" then return false end
    if c:match("^steam_app_%d+$") or c == "steam_proton" or c:lower():match("%.exe$") then return true end
    if not w.pid or w.pid <= 0 then return false end
    local f = io.open("/proc/" .. w.pid .. "/environ", "rb")
    if not f then return false end
    local id = ("\0" .. (f:read("*a") or "")):match("%zSteamGameId=(%d+)%z")
    f:close()
    return id ~= nil and id ~= "0"
end

local function opened(w)
    if not w then return end
    if big_picture(w) then
        if screen() then to_couch(w) end
    elseif game(w) and open_big_picture() and screen() then
        to_couch(w)
    end
end
hl.on("window.open", opened)
-- Steam can open the window first and title it "Steam Big Picture Mode" a moment later.
hl.on("window.title", function(w)
    if big_picture(w) and (w.workspace == nil or w.workspace.name ~= "couch") then opened(w) end
end)

-- Start Big Picture when the session starts with the couch screen on, and when it is
-- plugged in (or the TV wakes and comes back as a new screen). An open Big Picture just
-- moves back to it.
local function start()
    if not screen() or not has_steam() then return end
    local w = open_big_picture()
    if w then return to_couch(w) end
    hl.exec_cmd(steam .. " steam://open/bigpicture")
end
hl.on("hyprland.start", start)
hl.on("monitor.added", function(m)
    local s = screen()
    if s and s.name == m.name then start() end
end)
