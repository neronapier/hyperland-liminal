# Arquitectura

## Componentes

| Componente | Función |
|:--|:--|
| Hyprland | Compositor: gestiona ventanas, monitores, atajos y reglas |
| Quickshell | Ejecuta la interfaz: barra, paneles, buscador, notificaciones, bloqueo y ajustes |
| `liminal` | Programa en Rust: instala, actualiza y desinstala, y hace los trabajos que la interfaz le encarga |
| matugen | Rellena las plantillas de color de varios programas, llamado por `liminal` |

Al iniciar la sesión, Hyprland carga `hyprland.lua`. Este ejecuta la configuración base, después la de `custom/`, y lanza la interfaz con `liminal shell`, que la vuelve a abrir si se cierra por un fallo.

## Estructura del repositorio

```text
install.sh                  descarga los paquetes, los instala y ejecuta liminal install
rust/                       código de liminal
packages/                   PKGBUILD de los paquetes propios y build.sh, que los prepara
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
    translations/           traducciones
dots-extra/                 configuraciones opcionales
licenses/                   avisos de terceros
os/                         imagen ISO de Liminal OS (build.sh) y su instalador (setup/)
web/                        página del proyecto
```

El paquete `liminal` instala el programa en `/usr/bin/liminal` y una copia de `dots/` y `dots-extra/` en `/usr/share/hyperland-liminal`. `liminal install` copia desde ahí.

## El programa `liminal`

| Orden | Función |
|:--|:--|
| `install`, `update`, `uninstall`, `doctor` | [Instalación](instalacion.md) y diagnóstico |
| `wallpaper`, `colors` | Cambiar el fondo y calcular la paleta |
| `kde` | Llevar los colores a KDE, Qt, Kate y Konsole |
| `image` | Encontrar regiones en una captura, zonas despejadas del fondo y el color del texto |
| `thumbnails` | Miniaturas de los selectores de archivos y fondos |
| `files` | Motor de Archivos, el administrador de archivos: listar, copiar, mover, papelera, comprimidos y discos. `files open` abre la ventana (`archivos.qml`) y `files service` atiende «Mostrar en la carpeta». `files portal` es el diálogo de abrir y guardar de los demás programas (`org.freedesktop.impl.portal.FileChooser`): D-Bus lo arranca cuando hace falta, enseña `elegir.qml` y termina al minuto de no usarse. Si esa ventana no arranca, pasa la petición al de KDE o al de GTK |
| `apps` | [Programas](#programas-y-copias-del-sistema): buscar, instalar, quitar, actualizar y volver a una copia. `apps open` abre la ventana (`programas.qml`) |
| `view`, `calculator`, `camera`, `recorder` | Abrir Imágenes, la Calculadora, la Cámara y la Grabadora, y lo que estas necesitan de disco |
| `system` | Lo que consultan y cambian las páginas de «Sistema» de los [ajustes](#la-ventana-de-ajustes). Responde en JSON |
| `settings` | Abrir los ajustes en una página: `liminal settings displays`, o `displays/night` para ir a un grupo |
| `hyprconfig` | Guardar los ajustes de Hyprland que se cambian desde la interfaz |
| `ai`, `keyring` | Consultas a la IA (Gemini, Ollama y otros), y llavero |
| `screen` | Leer el texto de la pantalla y traducirlo |
| `shot`, `record`, `music`, `emoji`, `clipboard` | Capturas, recortes y texto de la pantalla, grabación, reconocer música, emojis e historial del portapapeles |
| `session`, `key`, `fetch`, `weather`, `calc` | Apagar y cerrar la sesión, los atajos cuando la interfaz no responde, descargas, el tiempo y los cálculos del buscador |
| `share` | Elegir qué pantalla o ventana se comparte |
| `gpu` | Uso de la tarjeta NVIDIA y [«Limpiar GPU»](personalizacion.md#botón-limpiar-gpu) |
| `launch`, `lock`, `geoclue-agent` | Abrir el primer programa disponible, datos para hyprlock y agente de ubicación |
| `i18n` | Mantener los archivos de traducción (para desarrollo) |

La interfaz y los atajos llaman a estas órdenes. `liminal --help` las muestra todas, y `liminal <orden> --help`, las opciones de cada una. Para añadir o cambiar órdenes, consulta [`rust/README.md`](../rust/README.md).

`liminal` usa programas externos cuando hacen un trabajo propio, como `hyprctl`, `matugen`, `ffmpeg` o `wf-recorder`. Los ejecuta directamente, sin pasar por una shell. La excepción es `liminal launch`, que usa `sh -c` con las órdenes tuyas que lleven tuberías u otra sintaxis de shell.

### Estado de la instalación

En `~/.local/state/hyperland-liminal`:

| Archivo | Contenido |
|:--|:--|
| `installed` | Suma SHA-256 y ruta de cada archivo tal como se instaló. Si la suma ya no coincide, el archivo se considera tuyo |
| `options` | Opciones `--skip-*` de la última instalación |
| `build` | Huella del paquete del que salieron los archivos. Si no es la del sistema, la interfaz se pone al día al salir de la sesión o al arrancar |
| `undo` | Cambios hechos en el sistema y la orden que revierte cada uno |
| `backups/` | Copias de lo sustituido después de la primera instalación |

## La ventana de ajustes

`settings.qml` enseña las páginas que enumera `modules/settings/SettingsIndex.qml`. El menú, el buscador, `liminal settings <página>` y el paso con `Ctrl + AvPág` salen de esa lista. Para añadir una página:

1. **La lógica, en Rust.** Un módulo en `rust/src/commands/system/` con su tabla `COMMANDS`, añadida a la lista de `system/mod.rs`. Leer imprime JSON; cambiar algo no imprime nada, y si falla devuelve una frase que entienda cualquiera. Las contraseñas llegan por la entrada estándar, nunca como argumento.
2. **La página, en `modules/settings/system/`.** Solo presenta. Este es el esqueleto:

```qml
SettingPage {
    id: root
    title: Translation.tr("Printers")
    loading: !status.loaded && status.error.length === 0
    error: status.error
    errorSource: change

    SystemCommand { id: status; Component.onCompleted: ask(["liminal", "system", "printers"]) }
    SystemCommand { id: change; onDone: status.ask(["liminal", "system", "printers"]) }

    SettingGroup {
        section: "general"
        title: Translation.tr("Printing")
        SettingSwitch {
            icon: "print"
            title: Translation.tr("Share the printer")
            checked: status.result?.shared ?? false
            onChanged: on => change.ask(["liminal", "system", "printers", "share", on ? "on" : "off"])
        }
    }
}
```

3. **Una línea en `SettingsIndex.qml`**, en «Sistema»: `id` (el de `liminal settings <id>`), icono de Material Symbols, nombre, archivo, `words` (otras palabras con las que se busca) y `entries` (cada ajuste y el `section` de su grupo).
4. **Los textos** en `translations/es_MX.json` y `en_US.json`.

Las piezas están en esa misma carpeta: `SettingRow`, `SettingSwitch`, `SettingChoice` (lista corta), `SettingPicker` (lista larga con buscador), `SettingRadio`, `SettingSlider`, `SettingText` (algo que se escribe y se guarda al momento), `SettingField`, `SettingButton`, `SettingDialog`, `FontPicker` y `SettingNotice`. Ya resuelven el teclado, el foco, los colores y los errores. Si un grupo se oculta, el que lo hace aparecer lleva su `section` en `leadsTo`: el buscador conduce a él mientras tanto.

Las páginas de «Personalización» están en `modules/settings/`, usan las mismas piezas y guardan en `Config.options`. Lo que casi nadie necesita va en «Avanzado». Una prueba comprueba que el buscador encuentra cada opción.

**Permisos.** Primero, el servicio del sistema que ya lo haga por D-Bus (`util/bus.rs`): pide permiso él mismo. Si no hay ninguno, una orden nueva y cerrada en `rust/src/bin/liminal-admin.rs`, que valida lo que recibe, y su acción en `packages/liminal/os.liminal.policy`. Nunca `sudo`, ni una orden que ejecute lo que le digan. Si se niega el permiso, `liminal` sale con el código 126 y la página lo dice sin tratarlo como un fallo.

## Programas y copias del sistema

La ventana solo presenta. `liminal apps` llama a pacman, y el trabajo lo hace un servicio aparte (`liminal-apps`), que sigue aunque se cierre la ventana o la sesión.

- **Copias.** Con la raíz en Btrfs, cada cambio guarda antes una copia del sistema con su núcleo. Con ext4, XFS o F2FS no hay copias, y lo dicen el instalador y la ventana.
- **Rescate.** Mientras dura un cambio, la copia recién hecha es la entrada predeterminada del arranque. Si se va la luz a medias, el equipo arranca en ella y avisa.
- **Núcleo anterior.** En cualquier disco, y también con `pacman` a mano, unos hooks de `liminal-os` guardan el núcleo, su imagen y sus módulos (con los de NVIDIA) antes de cambiarlos. Mientras dura el cambio arranca ese; después queda en el menú hasta que alguien entra en su escritorio con el nuevo. Si en `/boot` no cabe otro, no se empieza.
- **Flathub.** Lo hace `flatpak`, solo para el usuario y sin permisos, en un servicio suyo (`liminal-flathub`) con los mismos sucesos. No entra en las copias. Cancelar o fallar a medias borra lo que hubiera llegado.
- **Carpeta personal.** Volver a una copia no toca tus archivos, salvo los de la interfaz que no hayas modificado: vuelven a los de ese sistema en el arranque siguiente.

Las órdenes, los sucesos y los errores están en [`rust/README.md`](../rust/README.md), y el repositorio propio, en [Repositorio](repositorio.md).

## Firmware

La página solo presenta; `liminal system firmware` habla con [fwupd](https://fwupd.org) por D-Bus, que conoce los aparatos, comprueba las firmas y escribe. Lo nuestro es lo que rodea a eso:

- **Descarga.** Se comprueba la suma antes de entregar el archivo. Se puede cancelar hasta que empieza la escritura.
- **Mientras se escribe.** Lo hace un proceso aparte, que sigue aunque se cierre la ventana. Se pide a logind que no apague ni suspenda, y `liminal apps guard` lo explica a quien lo intente. Programas espera a que termine, y no se empieza si Programas está trabajando.
- **Al reiniciar.** Las placas se actualizan con una cápsula que fwupd deja en la partición EFI (`/boot`, `/efi` o `/boot/efi`) y una entrada para el siguiente arranque (`BootNext`). El orden de arranque no cambia, sea cual sea el cargador. Al volver, se avisa de cómo ha ido.
- **Avisos.** Una sola vez por versión. El número de aparatos con algo nuevo también sale en Programas › Actualizaciones, pero no entra en «Actualizar todo»: tiene otros riesgos y se confirma aparato por aparato.
- **Privacidad.** Se descarga la lista de LVFS, como mucho una vez al día. Los informes de cómo ha ido solo se envían si se activa en la página.

## Nombres internos

El sistema se llama Liminal OS y su escritorio, Umbra, pero el código conserva estos nombres, del original y de antes de llamarse así:

| Nombre | Dónde |
|:--|:--|
| `ii` | `~/.config/quickshell/ii`, la orden `qs -c ii` y la familia de paneles predeterminada |
| `illogical-impulse` | `~/.config/illogical-impulse`, con los ajustes y las indicaciones de IA propias, y el atributo de las claves en el llavero |
| `hyperland-liminal` | El repositorio, `/usr/share/hyperland-liminal` y `~/.local/state/hyperland-liminal` |

Se mantienen por compatibilidad: muchos archivos dependen de esas rutas, permite conservar los ajustes de una instalación previa, del original o de este proyecto, y facilita comparar e incorporar sus cambios. Por eso **no se puede tener a la vez** la interfaz del original y esta en el mismo usuario.

## Lenguajes

El instalador y las herramientas propias están en Rust. El proyecto entero no: esto es lo que queda en otros lenguajes y el motivo.

| Lenguaje | Dónde | Por qué |
|:--|:--|:--|
| QML y JavaScript | La interfaz | Es el lenguaje de Quickshell |
| Lua | `~/.config/hypr` | Es el formato de configuración de Hyprland |
| Bash | `install.sh` | Arranque mínimo: instala el paquete que contiene `liminal`, así que no puede depender de él |
| Bash | `packages/*/PKGBUILD` y `packages/build.sh` | `makepkg` exige ese formato. Solo se usan para preparar los paquetes |
| Bash | `packages/clave.sh` y `packages/ensayo-firma.sh` | Encadenan órdenes de `gpg` y `pacman`: así puede leerlos enteros quien vaya a confiarles la clave. Solo los usa quien publica |
| Bash | `os/build.sh`, `os/profiledef.sh` y `customize_airootfs.sh` | Son los de `mkarchiso`. Solo se usan para preparar la imagen ISO |
| Órdenes que escribe el usuario | `UserOrder.qml`, un solo sitio | Los programas de `apps` en la configuración, lo que sigue a `$` en el buscador y lo que propone la IA y se aprueba se escriben en el lenguaje de la shell. Todo lo demás son listas de argumentos u órdenes de `liminal`, y `rust/tests/interface.rs` lo comprueba |
| fish y zsh | `~/.config/fish` y `~/.config/zshrc.d` | Configuración de esas shells |
| GLSL | `services/hyprlandAntiFlashbangShader` | Sombreadores que carga Hyprland |

También hay archivos JSON (traducciones), plantillas de matugen y la configuración propia de cada programa.

El proyecto no usa bibliotecas de Python. El intérprete puede estar instalado de todos modos, porque lo piden kitty y otros paquetes de Arch.

## Importaciones de QML

| Grupo | Módulos principales |
|:--|:--|
| Qt | `QtQuick`, `QtQuick.Layouts`, `QtQuick.Controls`, `QtQuick.Effects`, `QtQuick.Shapes`, `Qt5Compat.GraphicalEffects`, `Qt.labs.synchronizer`, `Qt.labs.folderlistmodel` |
| Quickshell | `Quickshell`, `Quickshell.Io`, `Quickshell.Hyprland`, `Quickshell.Wayland`, `Quickshell.Widgets`, `Quickshell.Bluetooth` |
| Servicios de Quickshell | `Pipewire`, `UPower`, `Notifications`, `SystemTray`, `Mpris` (dentro de `Quickshell.Services`) |
| KDE | `org.kde.kirigami` |
| Propias | `qs.services`, `qs.modules.common`, `qs.modules.ii.*`, `qs.modules.waffle.*` |

El prefijo `qs` corresponde a la carpeta de la interfaz.

## Bibliotecas de Rust

Las que `liminal` usa directamente, según `rust/Cargo.toml`:

| Biblioteca | Uso |
|:--|:--|
| `material-colors` | Espacios de color de Material Design y parte del cuantizador |
| `image` | Leer y escribir imágenes |
| `serde_json`, `serde` | JSON y las opciones que llegan por D-Bus |
| `ureq` | Peticiones HTTP. El cifrado es `rustls`, enlazado dentro: con el OpenSSL del sistema, una actualización a medias podría impedir que `liminal` arranque |
| `roxmltree`, `flate2` | Leer el catálogo de programas (AppStream), que viene comprimido |
| `ring`, `base64` | Comprobar sumas y firmas; imágenes dentro de JSON |
| `dbus` | Hablar con los servicios del sistema desde los ajustes: cuentas, red, hora, energía |
| `zbus`, `wl-clipboard-rs` | Archivos: discos (UDisks2), el diálogo de abrir y guardar, y listas de archivos en el portapapeles |
| `sha1`, `sha2`, `md-5` | Sumas de archivos y nombres de las miniaturas |
| `regex`, `libc` | Expresiones regulares y llamadas al sistema |

Quedan enlazadas en el programa, no se instalan aparte. La lista completa, con sus licencias, está en `/usr/share/licenses/liminal/rust-crates.txt`, que se genera al compilar el paquete. Para compilar, consulta [Compilar desde el código](instalacion.md#compilar-desde-el-código).

## Programas externos

La lista completa está en [`packages/liminal/PKGBUILD`](../packages/liminal/PKGBUILD).

| Función | Programas |
|:--|:--|
| Sonido | PipeWire, WirePlumber (`wpctl`), `playerctl`, `cava` |
| Brillo y luz nocturna | `brightnessctl`, `ddcutil`, `hyprsunset` |
| Capturas y grabación | `grim`, `slurp`, `swappy`, `wf-recorder`, `hyprpicker`, ImageMagick |
| Reconocimiento de texto y música | `tesseract`, `songrec` |
| Portapapeles y entrada | `cliphist`, `wl-clipboard`, `ydotool`, `wtype` |
| Red y Bluetooth | NetworkManager (`nmcli`), BlueZ |
| Fondos de vídeo | `mpvpaper`, `ffmpeg` |
| Sesión | `hypridle`, `hyprlock`, `wlogout`, `gnome-keyring` |
| Buscador | `fuzzel` como alternativa, `qalc` para cálculos |
| Fórmulas | MicroTeX, en `/opt/MicroTeX` |
| Traducción | `translate-shell` |
| Ubicación | GeoClue |

Son opcionales y no se instalan: `nvidia-smi` (viene con las utilidades del controlador NVIDIA), `satty`, EasyEffects, `plasma-browser-integration`, Ollama y Cloudflare WARP.

### GPU

`services/GpuUsage.qml` mantiene un único proceso, `liminal gpu usage`, que entrega una línea de datos por intervalo. Si falla, lo intenta de nuevo a los 10 segundos; si no hay tarjeta NVIDIA o falta `nvidia-smi`, termina y no se repite. No envía datos fuera del equipo.

Con una tarjeta que no se apaga, ese proceso pasa a ser `nvidia-smi`. Si el núcleo puede dormirla (`power/control` en `auto`), mira antes su `runtime_status` en `/sys`, que no la despierta: dormida no se consulta, y sin trabajo se deja en paz 30 segundos para que pueda dormirse.

## Servicios de internet

La interfaz puede conectarse a los siguientes servicios. La mayoría depende de una acción tuya o de una opción; los iconos, las carátulas y la comprobación de actualizaciones se piden automáticamente.

| Función | Servicio | Cuándo |
|:--|:--|:--|
| Búsqueda por imagen | uguu.se y Google Lens | Al seleccionar una región con `Super+Shift+A` |
| Búsqueda web | Google, configurable en `search.engineBaseUrl` | Al buscar en la web desde el buscador |
| Chat de IA | Google Gemini, Mistral, OpenRouter y los modelos que añadas | Al enviar un mensaje; estos modelos necesitan tu clave |
| Traductor del panel | El motor de `translate-shell`, normalmente Google | Al traducir un texto |
| Traducción de la pantalla | El texto leído, al mismo servicio que el traductor del panel; la imagen, a ninguno | Al usarla; la primera vez lo explica y pregunta |
| Traducción de la interfaz con IA | Google Gemini | Al pedirla en Configuración o en la bienvenida |
| Clasificación del fondo | Google Gemini | Al cambiar de fondo, si activas `background.widgets.clock.cookie.aiStyling` (desactivado) |
| Reconocimiento de música | Shazam, mediante SongRec | Al activarlo |
| Tiempo | wttr.in | Si activas el tiempo (desactivado). Envía la ciudad o, con `bar.weather.enableGPS`, tus coordenadas |
| Panel de imágenes | yande.re, konachan.net, zerochan.net, danbooru.donmai.us, gelbooru.com, waifu.im y t.alcy.cc | Al buscar imágenes |
| Fondos aleatorios | konachan.net y osu.ppy.sh | Al pedirlos |
| Iconos de sitios | Google | Al mostrar las fuentes de una respuesta de IA. Envía el dominio, no la dirección completa; el icono queda guardado |
| Carátulas | La dirección que indique el reproductor | Al mostrar los controles multimedia |
| Actualizaciones pendientes | Los servidores de paquetes, mediante `liminal apps updates` | Cada 120 minutos, y al abrir Programas; lo periódico se desactiva con `updates.enableCheck` |
| Programas de Flathub | `dl.flathub.org` | La lista, al pulsar «Buscar también en Flathub», y desde entonces una vez por semana. Los iconos y permisos, al verlos; los programas, al instalarlos y actualizarlos |
| Firmware nuevo | LVFS (`cdn.fwupd.org` y `fwupd.org`), mediante fwupd | Una vez al día y al abrir Configuración › Firmware; lo periódico se desactiva con `updates.enableCheck`. Enviar cómo fue cada actualización está desactivado |
| Capturas de los programas | La dirección que da el catálogo de cada programa | Al abrir su ficha en Programas |
| Portal de redes públicas | nmcheck.gnome.org | Al abrir el portal de una red Wi-Fi |

GeoClue, que obtiene la ubicación, puede consultar sus propios servicios según su configuración.

### Búsqueda por imagen

1. La región seleccionada se recorta en tu equipo.
2. Se **sube el recorte a <https://uguu.se>**, un servicio público de alojamiento temporal ajeno a este proyecto.
3. Se abre Google Lens en el navegador con la dirección de esa imagen.

Quien tenga la dirección puede ver la imagen mientras siga publicada. **No uses esta función con contraseñas, documentos ni conversaciones privadas.**

Cambiar `search.imageSearch.imageSearchEngineBaseUrl` cambia el buscador, pero no evita la subida a uguu.se. El código está en `rust/src/commands/shot.rs`.

El reconocimiento de texto (`Super+Shift+X`) usa `tesseract` en tu equipo y no sube la imagen.

La **traducción de la pantalla** también lee la imagen en tu equipo, sin claves ni cuentas, y la borra al cerrar. Lo que sí sale es el texto leído, entero: va a Google, el mismo servicio del traductor del panel. La primera vez lo explica y pide permiso. De fábrica lee inglés; los demás idiomas se instalan desde la propia pantalla (de 2 a 24 MB cada uno).

### Limitar la IA

`policies.ai` admite `0` (desactivada), `1` (activada, valor inicial) y `2` (solo modelos locales). Los modelos de Ollama se consultan en `localhost:11434`. Las claves se guardan en el llavero del sistema.

La instalación, por su parte, descarga archivos de los repositorios de Arch y de GitHub.
