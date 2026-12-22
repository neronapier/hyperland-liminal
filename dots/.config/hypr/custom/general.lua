-- Fix: pantallazo negro y cambio de colores por HDMI al poner videos en pantalla completa.
-- cm_auto_hdr: evita que Hyprland cambie la salida a HDR al hacer fullscreen.
-- send_content_type: evita mandar el infoframe "video" al monitor (cambia su modo de imagen).
hl.config({
    render = {
        cm_auto_hdr = 0,
        send_content_type = false,
    },
})

-- Juegos en workspaces ocultos: renderizar a 30 FPS y no bloquearlos con fifo.
hl.config({
    misc = {
        render_unfocused_fps = 30,
    },
    render = {
        not_shown_fifo_lock = 1, -- 0 always, 1 ignore_unfocused (respeta render_unfocused), 2 never
    },
})

-- Ejemplo: forzar resolución y frecuencia de un monitor (nombres con: hyprctl monitors).
-- hl.monitor({ output = "HDMI-A-1", mode = "2560x1440@144", position = "auto", scale = 1 })
