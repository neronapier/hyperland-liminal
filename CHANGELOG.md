# Cambios

Cambios de hyperland-liminal respecto a [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland), commit `21733c3`.

## 0.1.0: Rust y paquetes propios (22 de diciembre de 2026)

### Cambiado

- **Un solo programa, `liminal`,** escrito en Rust, sustituye a los scripts de Python y Bash de la interfaz, de Hyprland y de hyprlock, y al instalador. El código está en `rust/`.
- **Sin entorno de Python.** Desaparecen `~/.local/state/quickshell/.venv` y sus 33 bibliotecas; si vienes de una versión anterior, `liminal install` borra ese entorno.
- **Sin AUR.** Los paquetes que Arch no tiene en sus repositorios se preparan con los PKGBUILD de `packages/` y se descargan de las publicaciones de este repositorio. `install.sh` comprueba su SHA-256.
- Un paquete, `liminal`, sustituye a los metapaquetes `illogical-impulse-*`.
- La instalación muestra un resumen de los cambios y pregunta dos veces, una por los archivos y otra por el sistema, en lugar de confirmar orden por orden.
- La copia de seguridad ya no es una pregunta: se hace siempre, salvo con `--skip-backup`.
- `mpvpaper`, para los fondos de vídeo, se instala con el resto.
- `plasma-browser-integration` pasa a ser opcional y no se instala.
- `gnome-desktop-4` deja de ser necesario: las miniaturas las genera `liminal`.

### Añadido

- `liminal update`, que aplica la versión nueva sin tocar los archivos que hayas modificado.
- `liminal uninstall`, que solo borra archivos instalados sin modificar y puede recuperar la copia de seguridad.
- `liminal doctor`, un diagnóstico para adjuntar al informar de un fallo.
- `--dry-run`, para ver los cambios sin hacerlos.

### Eliminado

- `./setup`, `./diagnose` y `sdata/`, con los archivos para Fedora, Gentoo y Nix.
- Las opciones `--skip-sysupdate`, `--skip-plasmaintg`, `--skip-alldeps`, `--skip-allgreeting`, `--clean`, `--exp-files`, `--via-nix` e `--ignore-outdate`, y las órdenes `exp-update` y `exp-merge`.

## Primera publicación (22 de diciembre de 2026)

Algunos puntos describen el instalador anterior, que la 0.1.0 sustituye.

### Corregido

- **hyprlock (pantalla de bloqueo de respaldo):** el instalador copia `hyprlock/check-capslock.sh`, `hyprlock/status.sh` y `hyprlock/colors.conf`, que `hyprlock.conf` necesita. Si ya existe `colors.conf`, se conserva.
- **Notificaciones en un monitor concreto:** la configuración declaraba `notifications.monitor`, pero la interfaz leía `notifications.forceMonitor`. Ahora se declara `forceMonitor`.
- **Barra:** se quita un `padding` que dependía de `widgetPadding`, una propiedad que no existe.
- **Dependencias que faltaban en Arch:** `gnome-desktop-4`, que usa el generador de miniaturas, y `plasma-systemmonitor`, el administrador de tareas predeterminado.

- **Instalador sin terminal:** si una orden falla y no se puede preguntar qué hacer, el instalador termina en lugar de repetirla sin fin.
- **Google Sans Flex:** la descarga usa `git fetch` y `git reset`, de modo que se puede repetir sobre una copia anterior.

### Añadido

- Servicio `GpuUsage`, que lee los datos de `nvidia-smi`, e indicador de VRAM en la barra horizontal.
- Datos de la GPU en la ventana emergente de recursos: VRAM, carga, temperatura, consumo, reloj y ventilador.
- Botón «Limpiar GPU» (`bar.utilButtons.showGpuClean`), desactivado de fábrica, con su interruptor en Ajustes y el script `scripts/gpu/clean-gpu.sh`. Solo cierra programas de IA conocidos.
- Traducción de los textos nuevos en `es_MX.json`. En automático, cualquier configuración regional en español (`es_ES`, `es_PE`…) carga esa traducción.
- `install.sh`, que descarga o actualiza el repositorio y ejecuta el instalador. La orden de instalación funciona en bash, zsh y fish.
- En `hypr/custom/general.lua`: `cm_auto_hdr = 0`, `send_content_type = false`, `render_unfocused_fps = 30` y `not_shown_fifo_lock = 1`.
- En `hypr/custom/rules.lua`: `render_unfocused` para ventanas de clase `steam_app*` y `gamescope`.

Los archivos de `hypr/custom` solo se copian si esa carpeta no existe.

### Cambiado

- **Quickshell** se instala desde `extra` (`quickshell>=0.3.2`). El metapaquete pasa de `illogical-impulse-quickshell-git` a `illogical-impulse-quickshell`.
- `adw-gtk-theme` y `ttf-material-symbols-variable` sustituyen a sus variantes `-git`. El instalador retira los paquetes antiguos.
- Las dependencias de todos los metapaquetes se instalan en una sola transacción de `yay`.
- Al retirar paquetes obsoletos, solo se intenta con los que están instalados.
- MicroTeX se compila en paralelo.
- La fuente Google Sans Flex se descarga sin su historial de Git.
- Nuevo fondo de pantalla predeterminado, `liminal_wallpaper.jpg`, generado por código para este proyecto (GPL-3.0).
- Los textos de presentación del instalador indican el nombre del proyecto y su origen, y la ventana de ajustes lleva el nombre del proyecto.

### Eliminado

- El fondo `default_wallpaper.png`.
- El README, las plantillas y los flujos de GitHub propios del repositorio original.
