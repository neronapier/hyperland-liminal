local home_dir = os.getenv("HOME")

-- Wayland
hl.env("ELECTRON_OZONE_PLATFORM_HINT", "auto")

-- Applications
local xdg_data_dirs_old = os.getenv("XDG_DATA_DIRS") or ""
hl.env("XDG_DATA_DIRS", home_dir .. "/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share:" .. xdg_data_dirs_old)

-- When a window of the interface fails, no window in English to report it: systemd keeps what happened (`coredumpctl`)
hl.env("QS_DISABLE_CRASH_HANDLER", "1")

-- Themes
hl.env("QT_QPA_PLATFORM", "wayland;xcb")
hl.env("QT_QPA_PLATFORMTHEME", "kde")
hl.env("XDG_MENU_PREFIX", "plasma-")
-- Without this, Qt programs draw the dialog of KDE themselves instead of asking for ours (`liminal files portal`)
hl.env("PLASMA_INTEGRATION_USE_PORTAL", "1")

-- Video decoding with NVIDIA, only when it is the one that draws the screen and its driver is working. Any other card is
-- recognized without help, and with two cards this would leave the other one without video.
local function first_line(path)
    local file = io.open(path)
    if not file then return "" end
    local line = file:read("l") or ""
    file:close()
    return line
end
if first_line("/sys/module/nvidia_drm/version") ~= "" then
    for i = 0, 7 do
        local card = "/sys/class/drm/card" .. i .. "/device/"
        if first_line(card .. "boot_vga") == "1" and first_line(card .. "vendor") == "0x10de" then
            hl.env("LIBVA_DRIVER_NAME", "nvidia")
        end
    end
end
