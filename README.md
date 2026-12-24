# Liminal OS

Un sistema operativo libre para PC, en español y basado en Arch Linux. Trae su propio instalador, un escritorio llamado **Umbra** y copias del sistema a las que se puede volver si un cambio sale mal.

Web: <https://liminal.mi-aula.com> · [Guía de Liminal OS](docs/liminal-os.md) · [Instalar solo Umbra en Arch](#umbra-sobre-arch) · [English](README.en.md)

![Escritorio con tres ventanas: un PDF, unas notas y la carpeta Documentos](docs/img/escritorio.jpg)

| Instalador | Programas |
|:--|:--|
| ![Instalador con el disco antes y después](docs/img/instalador.webp) | ![Ventana Programas](docs/img/programas.webp) |

- **Prueba sin instalar.** El USB abre el escritorio completo. Lo que hagas en él no se guarda.
- **Instalador con vista previa.** Enseña el disco antes y después, y no cambia nada hasta que lo confirmas.
- **Programas.** Busca, instala, quita y actualiza en una ventana. Antes de cada cambio guarda una copia del sistema, con Btrfs, y se puede volver a ella también desde el menú de arranque.
- **Disco cifrado, si quieres.** Con una clave de recuperación por si olvidas la contraseña.
- **Hibernación.** Se activa en Configuración, en «Energía».
- **Umbra.** Barra, paneles, buscador y configuración hechos con [Quickshell](https://quickshell.org) sobre [Hyprland](https://hyprland.org). Los colores salen del fondo de pantalla. Si la interfaz se cierra por un fallo, vuelve sola.
- **Aplicaciones propias.** Archivos, Imágenes, Calculadora, Cámara, Grabadora de voz y Escáner.

## Descarga

**Todavía no hay una imagen ISO publicada.** Cuando la haya estará en la [web](https://liminal.mi-aula.com/#descarga), con su suma SHA-256. Mientras tanto se puede [construir](docs/liminal-os.md#construir-la-imagen).

Pide un equipo x86_64 con UEFI, 4 GiB de memoria, 20 GiB de disco (mejor 40) y Secure Boot desactivado o en «Setup Mode»: así, el instalador lo [activa con claves de tu equipo](docs/liminal-os.md#arranque-seguro).

Las pruebas se han hecho en máquinas virtuales. **Faltan por probar en equipos físicos** las tarjetas NVIDIA, los juegos, la suspensión, la hibernación, el Wi-Fi, el Bluetooth, las impresoras y los escáneres. Compartir el equipo con Windows no tiene soporte. [Límites conocidos](docs/liminal-os.md#límites-conocidos).

## Umbra sobre Arch

Si ya usas Arch Linux o una derivada en x86_64, puedes instalar solo el escritorio. Umbra es una versión modificada de [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) (illogical-impulse), a partir del commit `21733c3`, y no es un proyecto oficial de end-4. La mayor parte del trabajo es del original. Antes se llamaba hyperland-liminal, nombre que conservan el repositorio y algunas carpetas.

Ejecuta esto con tu usuario normal, sin `sudo`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

La orden funciona en bash, zsh y fish. Descarga lo que Umbra necesita de la [última publicación](https://github.com/neronapier/hyperland-liminal/releases/latest), comprueba su SHA-256, actualiza el sistema con `pacman -Syu`, los instala y ejecuta `liminal install`, que copia la configuración. No usa AUR ni `yay`.

**Antes de empezar:** la instalación sustituye carpetas completas de `~/.config`, entre ellas `~/.config/quickshell`. Antes de cambiar nada muestra un resumen y pide permiso, y guarda copia de lo que sustituye en `~/ii-original-dots-backup`. Lee [qué se sobrescribe](docs/instalacion.md#qué-se-sobrescribe).

Al terminar, cierra la sesión y elige **Hyprland** en la pantalla de acceso. **No elijas la sesión UWSM.**

Dentro del escritorio, `Super` abre el buscador, `Super+F1` muestra los atajos y `Super+Intro` abre la terminal.

### Opciones

Son las de `liminal install`. Se añaden al final de la orden, después de `--`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)" -- --core
```

| Opción | Efecto |
|:--|:--|
| `--core` | Copia solo Quickshell, Hyprland y los iconos: deja como están Fish, fontconfig y los demás programas |
| `--skip-fish` | No toca la configuración de Fish |
| `--skip-hyprland` | No toca la configuración de Hyprland |
| `--skip-backup` | No guarda copia de lo que sustituye |
| `-f`, `--force` | No pregunta nada |
| `--dry-run` | Instala los paquetes, pero solo muestra lo que haría con tu configuración |

La lista completa está en [docs/instalacion.md](docs/instalacion.md#opciones).

### Cambios respecto al original

**Código e instalación**

- Los scripts de Python y Bash del original se han reescrito en Rust, en un solo programa: `liminal`. Ya no se crea un entorno de Python con 33 bibliotecas. La interfaz sigue en QML y la configuración de Hyprland, en Lua. [Qué no es Rust y por qué](docs/arquitectura.md#lenguajes).
- Los paquetes que Arch no tiene en sus repositorios se descargan ya preparados de las publicaciones de este repositorio. En tu equipo no se compila nada.
- Al actualizar y al desinstalar, `liminal` reconoce los archivos que has modificado.

**Corregido**

- La opción de mostrar las notificaciones en un monitor concreto usaba un nombre distinto en la configuración y en la interfaz. Ahora coinciden.
- Se declara una dependencia que faltaba: `plasma-systemmonitor`, el administrador de tareas.
- La pantalla de bloqueo de respaldo, hyprlock, recibe todo lo que necesita; antes faltaban archivos.
- Se quita de la barra una referencia a una propiedad inexistente.

**Añadido**

- VRAM de la GPU NVIDIA en la barra horizontal y, en su ventana emergente, carga, temperatura, consumo, reloj y ventilador.
- Botón opcional «Limpiar GPU», desactivado de fábrica. [Lee qué procesos cierra](docs/personalizacion.md#botón-limpiar-gpu) antes de activarlo.
- Ajustes de Hyprland para que los juegos de Steam/Proton y gamescope sigan dibujando en espacios de trabajo ocultos, y para evitar cambios de modo del monitor con vídeo a pantalla completa.
- Traducción al español de los textos nuevos y otro fondo de pantalla predeterminado.

El detalle está en [CHANGELOG.md](CHANGELOG.md).

### Límites de Umbra

- La instalación completa está probada en una máquina virtual con Arch recién instalado.
- No instala controladores de GPU ni configura el hardware.
- La información de la GPU y «Limpiar GPU» solo funcionan con NVIDIA (`nvidia-smi`).
- Algunas funciones usan servicios de internet. Por ejemplo, la búsqueda por imagen sube el recorte a uguu.se antes de abrir Google Lens. Consulta la [lista de servicios](docs/arquitectura.md#servicios-de-internet).

### Actualizar

Vuelve a ejecutar la orden de instalación. Conserva `~/.config/hypr/custom` y tus ajustes de `~/.config/illogical-impulse/config.json`; el resto se sustituye, con copia previa de lo que hayas modificado. Si prefieres que no toque los archivos modificados, usa [`liminal update`](docs/instalacion.md#actualizar).

### Desinstalar

```bash
liminal uninstall
```

Borra solo los archivos instalados que no has modificado y propone revertir los cambios del sistema. Los paquetes se quitan después con `pacman`: consulta [Desinstalar](docs/instalacion.md#desinstalar).

## Documentación

- [Guía de Liminal OS](docs/liminal-os.md)
- [Umbra sobre Arch: instalación, actualización y desinstalación](docs/instalacion.md)
- [Atajos de teclado](docs/atajos.md)
- [Personalización](docs/personalizacion.md)
- [Solución de problemas](docs/solucion-de-problemas.md)
- [Arquitectura, compilación y servicios de internet](docs/arquitectura.md)
- [Publicar una versión](docs/publicar.md)
- [Avisar de un fallo de seguridad](SECURITY.md)

## Créditos y licencia

- [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland), de end-4 y colaboradores: proyecto original, GPL-3.0.
- [end-4/rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs): formas de Material Design, Apache-2.0. Se incluye en `dots/.config/quickshell/ii/modules/common/widgets/shapes`.
- Código portado, bibliotecas de Rust y paquetes de terceros: [licenses/README.md](licenses/README.md).

Liminal OS y Umbra se distribuyen bajo la [GPL-3.0](LICENSE), igual que el original. **Esta es una versión modificada: los cambios se hacen desde el 22 de diciembre de 2026** y se describen en el [CHANGELOG](CHANGELOG.md). Se ofrece sin garantía. Liminal OS no forma parte del proyecto Arch Linux ni cuenta con su respaldo.
