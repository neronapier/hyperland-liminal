

-- Juegos (Proton/Battle.net: Hearthstone, etc.) siguen corriendo en workspaces ocultos.
-- Sin esto Hyprland deja de entregar frames a la ventana y el juego se "congela" al cambiar de workspace.
hl.window_rule({match = {class = "^(steam_app.*|gamescope)$" }, render_unfocused = true})
