# Comandos de `liminal`

Un único binario en `/usr/bin/liminal`. Cada módulo expone `pub fn run(args: Vec<String>) -> Res<i32>`
(el entero es el código de salida; `Err` se imprime en stderr y sale con 1).
Las opciones, la salida estándar y los códigos de salida son los del script antiguo, salvo que se indique.

| Comando | Módulo | Sustituye a |
|---|---|---|
| `wallpaper [opciones] [ruta]` | wallpaper.rs | colors/switchwall.sh |
| `wallpaper random konachan\|osu` | wallpaper.rs | colors/random/*.sh |
| `wallpaper restore` | wallpaper.rs | custom/scripts/__restore_video_wallpaper.sh |
| `colors generate [opciones]` | wallpaper.rs | generate_colors_material.py |
| `colors scheme-for <imagen>` | wallpaper.rs | scheme_for_image.py |
| `colors apply` | wallpaper.rs | applycolor.sh y material-code-set-color.sh |
| `kde [opciones]` | kde.rs | kde-material-you-colors-wrapper.sh y ese paquete Python |
| `image regions\|least-busy\|text-color [opciones]` | image_cmd.rs | images/*.py |
| `thumbnails [opciones]` | thumbnails.rs | thumbnails/* |
| `hyprconfig [opciones]` | hyprconfig.rs | hyprland/hyprconfigurator.py |
| `ai translate\|categorize-wallpaper\|ollama-models\|loaded-models\|primary-buffer` | ai.rs | scripts/ai/*, hypr scripts/ai/* |
| `gcloud token` (clave en `SERVICE_KEY_CONTENT`) | gcloud.rs | services/gCloud/token_from_key.py |
| `keyring is-unlocked\|lookup\|unlock` | keyring.rs | keyring/*.sh |
| `music recognize [-i -t -s]` | desktop.rs | recognize-music.sh |
| `record [opciones]` | desktop.rs | videos/record.sh |
| `gpu clean` | gpu.rs | gpu/clean-gpu.sh |
| `emoji [opciones]` | desktop.rs | fuzzel-emoji.sh (datos en `ii/assets/emojis.txt`) |
| `launch <cmd>...` | desktop.rs | launch_first_available.sh |
| `snip-search` | desktop.rs | snip_to_search.sh |
| `geoclue-agent` | desktop.rs | start_geoclue_agent.sh |
| `lock status\|capslock` | desktop.rs | hyprlock/{status,check-capslock}.sh |
| `i18n extract\|update\|clean\|sync\|status` | i18n.rs | translations/tools/* |
| `install\|uninstall\|update\|doctor` | install.rs | setup, sdata/**, diagnose |

Los datos instalados por el paquete están en `/usr/share/hyperland-liminal/dots` (misma estructura que `dots/`);
`LIMINAL_SHARE` cambia `/usr/share/hyperland-liminal` para pruebas.
