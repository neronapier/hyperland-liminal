-- There is nothing to point at until the bar is there. When the configuration is reloaded, it already is.
if #hl.get_layers() == 0 then
    hl.config({ cursor = { invisible = true } })
    local function show_cursor() hl.config({ cursor = { invisible = false } }) end
    hl.on("layer.opened", function(layer)
        if layer.namespace == "quickshell:bar" or layer.namespace == "quickshell:verticalBar" then show_cursor() end
    end)
    hl.timer(show_cursor, { timeout = 4000, type = "oneshot" })
end

-- `liminal shell` opens the interface again if it closes, but nobody watches `liminal shell`: with both gone and the screen
-- locked, there would be no way back in.
hl.on("layer.closed", function(closed)
    local function ours(layer) return layer.namespace:find("^quickshell") ~= nil end
    if not ours(closed) then return end
    for _, layer in ipairs(hl.get_layers()) do
        if ours(layer) and layer.address ~= closed.address then return end
    end
    hl.exec_cmd("liminal shell --check")
end)

-- put former exec-once commands inside the func and former exec commands outside
hl.on("hyprland.start", function ()

    -- Bar, wallpaper
    hl.exec_cmd("liminal geoclue-agent")
    hl.exec_cmd("liminal shell")
    hl.exec_cmd("liminal wallpaper restore")

    -- Core components (authentication, lock screen, notification daemon)
    hl.exec_cmd("gnome-keyring-daemon --start --components=secrets")
    hl.exec_cmd("hypridle")
    hl.exec_cmd("dbus-update-activation-environment --all")
    hl.timer(function() hl.exec_cmd("dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP") end,
        { timeout = 1000, type = "oneshot" }) -- Some fix idk

    -- Audio
    hl.exec_cmd("easyeffects --hide-window --service-mode")

    -- Clipboard: history
    hl.exec_cmd("wl-paste --type text --watch liminal clipboard store")
    hl.exec_cmd("wl-paste --type image --watch liminal clipboard store")

    -- Applications that the user has chosen in the settings
    hl.timer(function() hl.exec_cmd("liminal system startup run") end, { timeout = 3000, type = "oneshot" })

    -- Screen reader, for whoever left it on
    hl.exec_cmd("liminal system reader start")

    -- Cursor
    hl.exec_cmd("hyprctl setcursor Bibata-Modern-Classic 24")
end)
