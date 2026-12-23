-- ######## Steam ########
-- The store is tiled; what opens from it floats. Its menus have no title and place themselves.
hl.window_rule({match = {class = "^steam$", title = "negative:^(Steam)?$" }, float = true, center = true})
hl.window_rule({match = {class = "^steam$", title = "^notificationtoasts.*" }, center = false, no_initial_focus = true})

-- ######## Games ########
-- The tag is set below, on opening. The desktop stays out of the way: nothing is drawn around or animated, and the screen
-- does not turn off, since a controller does not count as activity.
hl.window_rule({match = {tag = "game" }, no_anim = true, no_blur = true, no_shadow = true, no_dim = true, opaque = true})
hl.window_rule({match = {tag = "game" }, immediate = true, idle_inhibit = "fullscreen"})

local function environment(pid)
    local file = io.open("/proc/" .. pid .. "/environ", "rb")
    if not file then return "" end
    local text = file:read("a") or ""
    file:close()
    return "\0" .. text
end

local function is_game(window)
    local class = window.class or ""
    if class == "steam" or class == "steamwebhelper" then return false end
    if class:find("^steam_app_") or class == "gamescope" or class:lower():find("^minecraft") or class:lower():find("%.exe$") then
        return true
    end
    -- Those made for Linux have any name, but Steam tells them which game they are.
    return environment(window.pid):find("\0SteamGameId=[1-9]") ~= nil
end

local registered = {}

hl.on("window.open", function(window)
    if not window or not window.pid or window.pid <= 1 or not is_game(window) then return end
    hl.dispatch(hl.dsp.window.tag({ tag = "+game", window = window }))
    if registered[window.pid] then return end
    registered[window.pid] = true
    -- GameMode by itself, without launch options. It forgets the game when it ends; if it is not installed, nothing happens.
    hl.exec_cmd("busctl --user --quiet call com.feralinteractive.GameMode /com/feralinteractive/GameMode "
        .. "com.feralinteractive.GameMode RegisterGameByPID ii " .. window.pid .. " " .. window.pid)
end)

hl.on("window.destroy", function(window)
    if window and window.pid then registered[window.pid] = nil end
end)
