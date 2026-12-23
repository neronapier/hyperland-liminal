HOME = os.getenv("HOME")

function is_file_exists(name)
   local f = io.open(name, "r")
   if f ~= nil then
      io.close(f)
      return true
   else
      return false
   end
end

function create_if_not_exists(path)
   if is_file_exists(path) then return false end
   local f = io.open(path, "w")
   if not f then return false end
   f:write("-- This file will not be overwritten across dots-hyprland updates.\n" ..
      "-- The file name is for the sake of organization and does not matter\n" ..
      "-- See the corresponding files in ~/.config/hypr/hyprland for examples\n")
   f:close()
   return true
end

function workspace_in_group(i)
    local curr = hl.get_active_workspace().id
    local newVal = math.floor((curr - 1) / workspaceGroupSize) * workspaceGroupSize + i
    -- hl.notification.create({ text = "curr " .. curr .. " floor " .. math.floor(curr / 10) .. " new " .. newVal, duration = 5000 })
    return newVal
end

-- Also the bar uses it
function toggle_scratchpad()
    hl.dispatch(hl.dsp.workspace.toggle_special("special"))
    local window, current = hl.get_active_window(), hl.get_active_workspace().id
    if hl.get_active_special_workspace() or current < 1 or not (window and window.workspace.special) then return end
    -- If there is nothing below, Hyprland leaves the keyboard in the window it has just hidden: only leaving the workspace takes it away
    hl.dispatch(hl.dsp.focus({ workspace = "emptynm" }))
    hl.dispatch(hl.dsp.focus({ workspace = current }))
end

-- custom/variables.lua may still name the launcher script that `liminal launch` replaced
function migrate_app_variables()
    for _, name in ipairs({ "terminal", "fileManager", "browser", "codeEditor", "officeSoftware", "textEditor", "volumeMixer", "settingsApp", "taskManager" }) do
        if type(_G[name]) == "string" then
            _G[name] = _G[name]:gsub('"?[^%s"]*/launch_first_available%.sh"?', "liminal launch")
        end
    end
end
