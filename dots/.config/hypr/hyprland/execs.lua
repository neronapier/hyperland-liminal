-- There is nothing to point at until the bar is there. When the configuration is reloaded, it already is.
if #hl.get_layers() == 0 then
    hl.config({ cursor = { invisible = true } })
    local function show_cursor() hl.config({ cursor = { invisible = false } }) end
    hl.on("layer.opened", function(layer)
        if layer.namespace == "quickshell:bar" or layer.namespace == "quickshell:verticalBar" then show_cursor() end
    end)
    hl.timer(show_cursor, { timeout = 4000, type = "oneshot" })
end

-- put former exec-once commands inside the func and former exec commands outside
hl.on("hyprland.start", function ()

    -- Bar, wallpaper
    hl.exec_cmd("liminal geoclue-agent")
    hl.exec_cmd("qs -c $qsConfig")
    hl.exec_cmd("liminal wallpaper restore")

    -- Core components (authentication, lock screen, notification daemon)
    hl.exec_cmd("gnome-keyring-daemon --start --components=secrets")
    hl.exec_cmd("hypridle")
    hl.exec_cmd("dbus-update-activation-environment --all")
    hl.exec_cmd("sleep 1 && dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP") -- Some fix idk

    -- Audio
    hl.exec_cmd("easyeffects --hide-window --service-mode")

    -- Clipboard: history
    --hl.exec_cmd("wl-paste --watch cliphist store")
    hl.exec_cmd("wl-paste --type text --watch bash -c 'cliphist store && qs -c $qsConfig ipc call cliphistService update'")
    hl.exec_cmd("wl-paste --type image --watch bash -c 'cliphist store && qs -c $qsConfig ipc call cliphistService update'")

    -- Applications that the user has chosen in the settings
    hl.exec_cmd("sleep 3 && liminal system startup run")

    -- Cursor
    hl.exec_cmd("hyprctl setcursor Bibata-Modern-Classic 24")
end)

-- It aborts, leaving a core dump, if the compositor goes away first
hl.on("hyprland.shutdown", function ()
    os.execute("pkill -x hyprsunset && timeout 0.5 pidwait -x hyprsunset")
end)
