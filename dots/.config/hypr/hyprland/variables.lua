-- Default variables
-- Copy these to ~/.config/hypr/custom/variables.lua to make changes in a dotfiles-update-friendly manner

-- The folder within ~/.config/quickshell containing the config
hl.env("qsConfig", "ii")

-- Apps
-- PULL REQUESTS ADDING MORE WILL NOT BE ACCEPTED, CONFIG FOR YOURSELF
terminal = "liminal launch --default terminal 'foot' 'kitty -1' 'alacritty' 'wezterm' 'konsole' 'kgx' 'uxterm' 'xterm'"
fileManager = "liminal launch --default files 'liminal files open' 'dolphin' 'nautilus' 'nemo' 'thunar' 'command -v yazi && kitty -1 fish -c yazi'"
browser = "liminal launch --default browser 'google-chrome-stable' 'zen-browser' 'firefox' 'brave' 'chromium' 'microsoft-edge-stable' 'opera' 'librewolf'"
codeEditor = "liminal launch 'windsurf' 'antigravity' 'code' 'codium' 'cursor' 'zed' 'zedit' 'zeditor' 'kate' 'gnome-text-editor' 'emacs' 'command -v nvim && kitty -1 nvim' 'command -v micro && kitty -1 micro'"
officeSoftware = "liminal launch 'wps' 'onlyoffice-desktopeditors' 'libreoffice'"
textEditor = "liminal launch --default text 'gnome-text-editor' 'kate' 'emacs'"
volumeMixer = "liminal launch 'liminal settings sound' 'pavucontrol-qt' 'pavucontrol'"
settingsApp = "liminal launch 'liminal settings' 'systemsettings' 'gnome-control-center' 'better-control'"
taskManager = "liminal launch 'gnome-system-monitor' 'plasma-systemmonitor --page-name Processes' 'command -v btop && kitty -1 fish -c btop'"

workspaceGroupSize = 10
