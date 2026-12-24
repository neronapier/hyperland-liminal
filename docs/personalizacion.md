# Personalización

## Dónde guardar tus cambios

| Ubicación | Uso | Al actualizar |
|:--|:--|:--|
| `~/.config/illogical-impulse/config.json` | Ajustes de la interfaz | Se conserva |
| `~/.config/hypr/custom/` | Tu configuración de Hyprland | Se conserva |
| `~/.config/quickshell/ii/` | Código de la interfaz | Se sobrescribe, con copia previa |
| `~/.config/hypr/hyprland/` | Configuración base de Hyprland | Se sobrescribe, con copia previa |

Con [`liminal update`](instalacion.md#actualizar) también se conservan los archivos que hayas modificado en las dos últimas.

Los nombres `ii` e `illogical-impulse` vienen del original y se mantienen por compatibilidad. [Más detalles](arquitectura.md#nombres-internos).

## Ajustes de la interfaz

Pulsa `Super+I`. También puedes editar `config.json`: los cambios se cargan al guardar.

Todas las opciones y sus valores iniciales están en `dots/.config/quickshell/ii/modules/common/Config.qml`. En esta documentación, `bar.utilButtons.showGpuClean` equivale a:

```json
{
  "bar": {
    "utilButtons": {
      "showGpuClean": true
    }
  }
}
```

Modifica la clave dentro del archivo existente, sin reemplazarlo por este fragmento.

## Idioma

Con `language.ui` en `auto`, la interfaz busca una traducción con el nombre exacto de tu configuración regional. Si no existe, usa otra variante del mismo idioma: con `es_ES` o `es_PE` carga `es_MX`. Para fijar un idioma, elígelo en Configuración o en `config.json`:

```json
"language": { "ui": "es_MX" }
```

Hay catorce idiomas. El español y el inglés son los de origen, y se escriben junto con la interfaz. Alemán, chino simplificado, francés, hebreo, indonesio, italiano, japonés, portugués de Brasil, ruso, turco, ucraniano y vietnamita están completos, pero son una traducción automática que no ha revisado ningún hablante nativo: puede haber frases raras. El portugués de Portugal usa el de Brasil, y el chino tradicional, el simplificado. En hebreo, las ventanas de los programas se leen de derecha a izquierda; la barra y los paneles, todavía no.

En esos doce idiomas sigue en inglés:

- el menú de arranque y las imágenes del instalador;
- los errores poco frecuentes (los habituales están traducidos);
- los permisos de administrador;
- la descripción de los programas propios en otros menús (el nombre sí está traducido);
- la búsqueda de emojis y los nombres de las ciudades;
- el apartado «Arranque seguro» y sus avisos;
- los mensajes de `liminal` en la terminal que no son errores.

Para corregir o añadir textos, mira `dots/.config/quickshell/ii/translations/tools/README.md`.

## Fondo y colores

`Ctrl+Super+T` abre el selector de fondos. Los colores se generan a partir de la imagen y se aplican a la interfaz, el terminal y las aplicaciones Qt; cada destino se puede desactivar en `appearance.wallpaperTheming`.

`Ctrl+Super+Shift+D` alterna entre claro y oscuro. Los fondos de vídeo se muestran con `mpvpaper`.

## Familias de paneles

Hay dos: `ii`, la predeterminada, y `waffle`. Cambia con `Ctrl+Super+P` o con la opción `panelFamily`. Lo añadido en este proyecto para la GPU está en `ii`.

## Notificaciones en un monitor concreto

Por defecto aparecen en el monitor activo. Para fijar uno, usa Configuración o estas opciones:

```json
"notifications": {
  "forceMonitor": { "enable": true, "name": "HDMI-A-1" }
}
```

`hyprctl monitors` muestra los nombres.

## Información de la GPU

Con una GPU NVIDIA y `nvidia-smi` disponible, la barra horizontal muestra la VRAM usada. Al pasar el puntero por los recursos aparecen los demás datos. La barra vertical no tiene el indicador, pero sí los datos en la ventana emergente.

En un portátil con dos tarjetas, la NVIDIA se apaga cuando nadie la usa. La barra no la despierta: mientras duerme, el indicador desaparece, y si está encendida sin trabajo se lee como mucho cada 30 segundos.

El intervalo de lectura es `resources.updateInterval`, en milisegundos (3000 por defecto). Reinicia los widgets con `Ctrl+Super+R` tras cambiarlo.

## Botón «Limpiar GPU»

Cierra procesos de IA locales para liberar VRAM. Está desactivado de fábrica (`bar.utilButtons.showGpuClean: false`). Se activa en Configuración, dentro de los botones de utilidad de la barra, y solo aparece en la barra horizontal, si hay sitio y se detecta una GPU NVIDIA.

**Actúa al primer clic, sin pedir confirmación.** Envía SIGTERM a los procesos que cumplen estas tres condiciones:

1. `nvidia-smi` los incluye entre los procesos de cómputo.
2. Pertenecen a tu usuario.
3. Son uno de los programas de esta tabla.

| Se reconoce por | Programas |
|:--|:--|
| Nombre del ejecutable | `llama-server`, `llama-cli`, `whisper-server` y `whisper-cli`; `ollama`; `vllm` y `sglang`, también cuando sus procesos se llaman `VLLM::…`; y los que empiezan por `koboldcpp` |
| Script o módulo que ejecuta Python | `vllm`, `sglang`, `koboldcpp` y `whisper`, solos o seguidos de un punto (`koboldcpp.py`, `vllm.entrypoints…`), y los que empiezan por `comfyui` |
| Carpeta de `main.py`, si es lo que ejecuta Python | Los mismos nombres. Es como arranca ComfyUI: `python main.py` dentro de `ComfyUI` |

No se distinguen mayúsculas.

Ten en cuenta que:

- Los demás programas de Python no se tocan, tampoco los entrenamientos.
- Los argumentos no cuentan: abrir un archivo llamado `whisper.mkv` en un reproductor no lo cierra.
- Un programa conocido con otro nombre no se detecta, por ejemplo ComfyUI en una carpeta renombrada o `whisperx`.
- El trabajo en curso de los programas que cierra se pierde.
- No cierra procesos de otros usuarios. Por eso no afecta a Ollama si se ejecuta como servicio con su propio usuario.
- No fuerza el cierre. Espera unos 10 segundos y avisa si algún proceso sigue activo.
- Un servicio configurado para reiniciarse puede volver a ocupar la VRAM.

La orden es `liminal gpu clean` y su código está en `rust/src/commands/gpu.rs`.

## Hyprland

La configuración usa Lua. Edita los archivos de `~/.config/hypr/custom/`:

| Archivo | Contenido |
|:--|:--|
| `variables.lua` | Aplicaciones predeterminadas |
| `keybinds.lua` | Atajos |
| `general.lua` | Opciones generales y monitores |
| `rules.lua` | Reglas de ventanas |
| `execs.lua` | Programas de inicio |
| `env.lua` | Variables de entorno |

### Aplicaciones predeterminadas

En `variables.lua`:

```lua
terminal = "kitty -1"
browser = "firefox"
```

### Atajos propios

En `keybinds.lua`:

```lua
hl.bind("SUPER + F9", hl.dsp.exec_cmd("firefox"), { description = "App: Firefox" })
```

El texto anterior a los dos puntos es la categoría en la lista de `Super+F1`.

### Monitores

En `general.lua`:

```lua
hl.monitor({ output = "HDMI-A-1", mode = "2560x1440@144", position = "auto", scale = 1 })
```

También se cargan `~/.config/hypr/monitors.lua` y `workspaces.lua`, si existen. El primero lo escribe Configuración › Pantallas y manda sobre `general.lua`. Los dos sirven también con nwg-displays.

### Ajustes incluidos para juegos y vídeo

`custom/general.lua` y `custom/rules.lua` traen estos valores:

| Ajuste | Finalidad |
|:--|:--|
| `render_unfocused` para `steam_app*` y `gamescope` | Que los juegos sigan dibujando en espacios de trabajo ocultos |
| `render_unfocused_fps = 30` | Limitar a 30 FPS esas ventanas ocultas |
| `not_shown_fifo_lock = 1` | Respetar `render_unfocused` en ventanas que no se ven |

Además, `hyprland/games.lua` reconoce los juegos por su ventana o por la variable `SteamGameId`: les quita animaciones, sombras y desenfoque, impide que se apague la pantalla mientras están a pantalla completa y los registra en GameMode.

Los juegos ocultos seguirán usando la GPU.

La salida no cambia a HDR al pasar a pantalla completa (`cm_auto_hdr = 0`, en `hyprland/general.lua`), porque algunas pantallas HDMI se quedan en negro. Se enciende en Configuración › Pantallas, si la pantalla admite HDR. Tampoco se avisa al monitor de que hay un vídeo (`send_content_type = false`), para que no cambie su modo de imagen.

**Si ya tenías `~/.config/hypr/custom`, la instalación no copia estos ajustes.** Cópialos a mano desde `/usr/share/hyperland-liminal/dots/.config/hypr/custom/` si los quieres.
