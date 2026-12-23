-- Hyprland for the login screen only: it shows the SDDM theme and nothing else.
local function read(path)
    local f = io.open(path)
    if not f then return "" end
    local text = f:read("a")
    f:close()
    return text
end

local keys = read("/etc/vconsole.conf")
local function xkb(name) return keys:match("XKB" .. name .. '="?([^"\n]*)') or "" end

hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })
hl.config({
    input = {
        kb_layout = xkb("LAYOUT") ~= "" and xkb("LAYOUT") or "us",
        kb_variant = xkb("VARIANT"),
        kb_model = xkb("MODEL"),
        kb_options = xkb("OPTIONS"),
        numlock_by_default = true,
        touchpad = { tap_to_click = true },
    },
    misc = {
        disable_hyprland_logo = true,
        disable_splash_rendering = true,
        background_color = "rgb(14151f)",
        key_press_enables_dpms = true,
        mouse_move_enables_dpms = true,
    },
    animations = { enabled = false },
    ecosystem = { no_update_news = true, no_donation_nag = true },
    xwayland = { enabled = false },
})

-- The theme cannot talk to the compositor: it writes here the layout that the user picks.
local last = ""
hl.timer(function()
    local layout = read("/run/liminal-greeter/layout"):match("^[a-z]+$")
    if layout and layout ~= last then
        last = layout
        hl.config({ input = { kb_layout = layout, kb_variant = layout == xkb("LAYOUT") and xkb("VARIANT") or "" } })
    end
end, { timeout = 250, type = "repeat" })
