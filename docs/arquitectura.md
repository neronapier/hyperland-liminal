# Arquitectura

## Componentes

| Componente | Función |
|:--|:--|
| Hyprland | Compositor: gestiona ventanas, monitores, atajos y reglas |
| Quickshell | Ejecuta la interfaz: barra, paneles, buscador, notificaciones, bloqueo y ajustes |
| matugen y scripts de Python | Generan los colores a partir del fondo |
| `setup` y `sdata/` | Instalan, actualizan y desinstalan |

Al iniciar la sesión, Hyprland carga `hyprland.lua`. Este ejecuta la configuración base, después la de `custom/`, y lanza la interfaz con `qs -c ii`.

## Estructura del repositorio

```text
install.sh                  descarga el repositorio y ejecuta setup
setup                       instalador y demás subórdenes
sdata/                      código del instalador y dependencias por distribución
dots/                       archivos que se copian a la carpeta personal
  .config/hypr/             Hyprland
    hyprland/               configuración base
    custom/                 configuración del usuario
  .config/quickshell/ii/    interfaz
    shell.qml               punto de entrada
    settings.qml            ventana de ajustes
    panelFamilies/          familias de paneles
    modules/                componentes visuales
    services/               datos y acciones del sistema
    scripts/                programas auxiliares
    translations/           traducciones
dots-extra/                 configuraciones opcionales
licenses/                   avisos de terceros
```

## Nombres internos

El proyecto se llama hyperland-liminal, pero conserva estos nombres del original:

| Nombre | Dónde |
|:--|:--|
| `ii` | `~/.config/quickshell/ii`, la orden `qs -c ii` y la familia de paneles predeterminada |
| `illogical-impulse` | `~/.config/illogical-impulse`, con los ajustes, las indicaciones de IA propias y el registro de la instalación |
| `illogical-impulse-*` | Metapaquetes de Arch |
| `ILLOGICAL_IMPULSE_VIRTUAL_ENV` | Variable con la ruta del entorno de Python |

Se mantienen por compatibilidad: muchos archivos dependen de esas rutas, permite conservar los ajustes de una instalación previa del original y facilita comparar e incorporar sus cambios. Por eso **no se puede tener a la vez** la interfaz del original y esta en el mismo usuario.

## Lenguajes

| Lenguaje | Uso |
|:--|:--|
| QML y JavaScript | Interfaz y servicios |
| Lua | Configuración de Hyprland |
| Bash | Instalador y scripts |
| Python | Colores, análisis de imágenes, miniaturas y credenciales de Google Cloud |
| GLSL | Sombreadores |

También hay archivos JSON (traducciones y ajustes) y de configuración de cada programa.

## Importaciones de QML

| Grupo | Módulos principales |
|:--|:--|
| Qt | `QtQuick`, `QtQuick.Layouts`, `QtQuick.Controls`, `QtQuick.Effects`, `QtQuick.Shapes`, `Qt5Compat.GraphicalEffects`, `Qt.labs.synchronizer`, `Qt.labs.folderlistmodel` |
| Quickshell | `Quickshell`, `Quickshell.Io`, `Quickshell.Hyprland`, `Quickshell.Wayland`, `Quickshell.Widgets`, `Quickshell.Bluetooth` |
| Servicios de Quickshell | `Pipewire`, `UPower`, `Notifications`, `SystemTray`, `Mpris` (dentro de `Quickshell.Services`) |
| KDE | `org.kde.kirigami` |
| Propias | `qs.services`, `qs.modules.common`, `qs.modules.ii.*`, `qs.modules.waffle.*` |

El prefijo `qs` corresponde a la carpeta de la interfaz.

## Python

El instalador usa `uv` para crear un entorno de Python 3.12 en `~/.local/state/quickshell/.venv`. Las dependencias directas están en `sdata/uv/requirements.in`, y las versiones exactas, en `requirements.txt`.

| Biblioteca | Uso en los scripts |
|:--|:--|
| `materialyoucolor`, `pillow` | Generar la paleta |
| `opencv-contrib-python`, `numpy` | Analizar imágenes: regiones, zonas despejadas y color del texto |
| `pygobject`, `click`, `loguru`, `tqdm` | Generar miniaturas |
| `google-auth`, `requests` | Obtener credenciales de Google Cloud |
| `kde-material-you-colors` | Aplicar colores a KDE y Qt |

La lista incluye además `build`, `setuptools-scm`, `wheel`, `pywayland`, `psutil`, `libsass`, `material-color-utilities`, `setproctitle` y `pycairo`.

## Programas externos

La lista completa está en los `PKGBUILD` de `sdata/dist-arch/`.

| Función | Programas |
|:--|:--|
| Sonido | PipeWire, WirePlumber (`wpctl`), `playerctl`, `cava`, `pavucontrol-qt` |
| Brillo y luz nocturna | `brightnessctl`, `ddcutil`, `hyprsunset` |
| Capturas y grabación | `grim`, `slurp`, `hyprshot`, `swappy`, `wf-recorder`, `hyprpicker`, ImageMagick |
| Reconocimiento de texto y música | `tesseract`, `songrec` |
| Portapapeles y entrada | `cliphist`, `wl-clipboard`, `ydotool`, `wtype` |
| Red y Bluetooth | NetworkManager (`nmcli`), Bluedevil |
| Sesión | `hypridle`, `hyprlock`, `wlogout`, `gnome-keyring` |
| Buscador | `fuzzel` como alternativa, `qalc` para cálculos |
| Fórmulas | MicroTeX, en `/opt/MicroTeX` |
| Traducción | `translate-shell` |
| Ubicación | GeoClue |

Son opcionales y no se instalan: `nvidia-smi` (viene con las utilidades del controlador NVIDIA), `mpvpaper`, `satty`, EasyEffects, Ollama y Cloudflare WARP.

### GPU

`services/GpuUsage.qml` mantiene un único proceso `nvidia-smi` que entrega una línea de datos por intervalo. Si termina, lo intenta de nuevo a los 10 segundos. No envía datos fuera del equipo.

## Servicios de internet

La interfaz puede conectarse a los siguientes servicios. La mayoría depende de una acción tuya o de una opción; los iconos, las carátulas y la comprobación de actualizaciones se piden automáticamente.

| Función | Servicio | Cuándo |
|:--|:--|:--|
| Búsqueda por imagen | uguu.se y Google Lens | Al seleccionar una región con `Super+Shift+A` |
| Búsqueda web | Google, configurable en `search.engineBaseUrl` | Al buscar en la web desde el buscador |
| Chat de IA | Google Gemini, Mistral, OpenRouter y los modelos que añadas | Al enviar un mensaje; estos modelos necesitan tu clave |
| Traductor del panel | El motor de `translate-shell`, normalmente Google | Al traducir un texto |
| Traducción de la pantalla | Google Cloud Vision y Translation | Al usarla, con tu clave de cuenta de servicio |
| Traducción de la interfaz con IA | Google Gemini | Al pedirla en Ajustes o en la bienvenida |
| Clasificación del fondo | Google Gemini | Al cambiar de fondo, si activas `background.widgets.clock.cookie.aiStyling` (desactivado) |
| Reconocimiento de música | Shazam, mediante SongRec | Al activarlo |
| Tiempo | wttr.in | Si activas el tiempo (desactivado). Envía la ciudad o, con `bar.weather.enableGPS`, tus coordenadas |
| Panel de imágenes | yande.re, konachan.net, zerochan.net, danbooru.donmai.us, gelbooru.com, waifu.im y t.alcy.cc | Al buscar imágenes |
| Fondos aleatorios | konachan.net y osu.ppy.sh | Al pedirlos |
| Iconos de sitios | Google | Al mostrar resultados del buscador que contienen enlaces, **incluido el historial del portapapeles**, o las fuentes de una respuesta de IA. Envía el dominio, no la dirección completa; el icono queda guardado |
| Carátulas | La dirección que indique el reproductor | Al mostrar los controles multimedia |
| Actualizaciones pendientes | Los servidores de paquetes, mediante `checkupdates` | Cada 120 minutos si `checkupdates` está instalado; se desactiva con `updates.enableCheck` |
| Portal de redes públicas | nmcheck.gnome.org | Al abrir el portal de una red Wi-Fi |

GeoClue, que obtiene la ubicación, puede consultar sus propios servicios según su configuración.

### Búsqueda por imagen

1. La región seleccionada se recorta en tu equipo.
2. `curl` **sube el recorte a <https://uguu.se>**, un servicio público de alojamiento temporal ajeno a este proyecto.
3. Se abre Google Lens en el navegador con la dirección de esa imagen.

Quien tenga la dirección puede ver la imagen mientras siga publicada. **No uses esta función con contraseñas, documentos ni conversaciones privadas.**

Cambiar `search.imageSearch.imageSearchEngineBaseUrl` cambia el buscador, pero no evita la subida a uguu.se. El código está en `modules/common/utils/ScreenshotAction.qml`, y el del script de respaldo, en `hypr/hyprland/scripts/snip_to_search.sh`.

El reconocimiento de texto (`Super+Shift+X`) usa `tesseract` en tu equipo y no sube la imagen.

### Limitar la IA

`policies.ai` admite `0` (desactivada), `1` (activada, valor inicial) y `2` (solo modelos locales). Los modelos de Ollama se consultan en `localhost:11434`. Las claves se guardan en el llavero del sistema.

El instalador, por su parte, descarga archivos de los repositorios de Arch, AUR, GitHub y el índice de paquetes de Python.
