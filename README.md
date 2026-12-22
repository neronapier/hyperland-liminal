# hyperland-liminal

Configuración de escritorio para [Hyprland](https://hyprland.org) en Arch Linux y derivadas, con barra, paneles laterales, buscador, ajustes y pantalla de bloqueo hechos con [Quickshell](https://quickshell.org).

Es una versión modificada de [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) (illogical-impulse), a partir del commit `21733c3`. La mayor parte del trabajo es del proyecto original; aquí se corrigen algunos fallos, se simplifica la instalación en Arch y se añade información de la GPU. No es un proyecto oficial de end-4.

Web: <https://liminal.mi-aula.com> · [English](README.en.md)

![Escritorio](docs/img/escritorio.jpg)

| Ajustes | Panel lateral |
|:--|:--|
| ![Ventana de ajustes](docs/img/ajustes.jpg) | ![Panel lateral](docs/img/lateral.jpg) |

## Instalación rápida

Solo Arch y derivadas, en x86_64. Ejecútalo con tu usuario normal, sin `sudo`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

La orden funciona en bash, zsh y fish. El script clona el repositorio en `~/.local/share/hyperland-liminal` y ejecuta `./setup install`. Al principio pregunta si quieres confirmar cada orden antes de ejecutarla.

**Antes de empezar:** el instalador escribe en `~/.config` y sustituye carpetas completas, entre ellas `~/.config/quickshell`. Acepta la copia de seguridad que ofrece (`~/ii-original-dots-backup`) y lee [qué se sobrescribe](docs/instalacion.md#qué-se-sobrescribe).

Al terminar, cierra la sesión y elige **Hyprland** en la pantalla de acceso. **No elijas la sesión UWSM.**

Dentro del escritorio, `Super` abre el buscador, `Super+/` muestra los atajos y `Super+Enter` abre la terminal.

## Opciones

Se añaden al final de la orden, después de `--`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)" -- --core --skip-sysupdate
```

| Opción | Efecto |
|:--|:--|
| `--core` | No instala la integración de Plasma con el navegador ni copia la configuración de Fish, fontconfig y otros programas |
| `-s`, `--skip-sysupdate` | No ejecuta `pacman -Syu` |
| `--skip-fish` | No toca la configuración de Fish |
| `--skip-hyprland` | No toca la configuración de Hyprland |
| `--skip-backup` | No ofrece la copia de seguridad |
| `-f`, `--force` | No pide confirmación para cada orden |

La lista completa está en [docs/instalacion.md](docs/instalacion.md#opciones).

## Cambios respecto al original

**Corregido**

- El instalador copia los scripts que usa hyprlock, la pantalla de bloqueo de respaldo (`hyprlock/status.sh` y `check-capslock.sh`) y su archivo de colores; antes se omitían.
- La opción de mostrar las notificaciones en un monitor concreto usaba un nombre distinto en la configuración y en la interfaz. Ahora coinciden.
- Se declaran dos dependencias que faltaban: `gnome-desktop-4` (miniaturas) y `plasma-systemmonitor` (administrador de tareas predeterminado).
- Se quita de la barra una referencia a una propiedad inexistente.
- Si una orden falla y no hay terminal para preguntar, el instalador termina en lugar de repetirla sin fin.

**Añadido**

- VRAM de la GPU NVIDIA en la barra horizontal y, en su ventana emergente, carga, temperatura, consumo, reloj y ventilador.
- Botón opcional «Limpiar GPU», desactivado de fábrica. [Lee qué procesos cierra](docs/personalizacion.md#botón-limpiar-gpu) antes de activarlo.
- Ajustes de Hyprland para que los juegos de Steam/Proton y gamescope sigan dibujando en espacios de trabajo ocultos, y para evitar cambios de modo del monitor con vídeo a pantalla completa.
- Traducción al español de los textos nuevos y otro fondo de pantalla predeterminado.

**Instalación en Arch**

- Quickshell, `adw-gtk-theme` y `ttf-material-symbols-variable` se instalan desde los repositorios oficiales, ya compilados.
- Las dependencias se piden en una sola transacción de `yay`, y MicroTeX se compila usando todos los núcleos.

El detalle está en [CHANGELOG.md](CHANGELOG.md).

## Límites

- El instalador rápido solo funciona en Arch y derivadas. Los directorios de Fedora, Gentoo y Nix se heredan del original y no se han probado aquí.
- La instalación completa de paquetes aún no se ha probado en un Arch recién instalado; pruébala antes en una máquina virtual. Sí se han probado la descarga, la copia de archivos y el arranque de la interfaz.
- No instala controladores de GPU ni configura el hardware.
- Siguen haciendo falta algunos paquetes de AUR, y MicroTeX se compila en tu equipo.
- La información de la GPU y «Limpiar GPU» solo funcionan con NVIDIA (`nvidia-smi`).
- Algunas funciones usan servicios de internet. Por ejemplo, la búsqueda por imagen sube el recorte a uguu.se antes de abrir Google Lens. Consulta la [lista de servicios](docs/arquitectura.md#servicios-de-internet).

## Actualizar

Vuelve a ejecutar la orden de instalación: actualiza el repositorio y repite el proceso. Conserva `~/.config/hypr/custom` y tus ajustes de `~/.config/illogical-impulse/config.json`, pero sobrescribe el resto. Más en [Actualizar](docs/instalacion.md#actualizar).

## Desinstalar

```bash
cd ~/.local/share/hyperland-liminal
./setup uninstall
```

No revierte todo y puede borrar archivos que ya tenías. Lee antes [Desinstalar](docs/instalacion.md#desinstalar).

## Documentación

- [Instalación, actualización y desinstalación](docs/instalacion.md)
- [Atajos de teclado](docs/atajos.md)
- [Personalización](docs/personalizacion.md)
- [Solución de problemas](docs/solucion-de-problemas.md)
- [Arquitectura y servicios de internet](docs/arquitectura.md)

## Créditos y licencia

- [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland), de end-4 y colaboradores: proyecto original, GPL-3.0.
- [end-4/rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs): formas de Material Design, Apache-2.0. Se incluye en `dots/.config/quickshell/ii/modules/common/widgets/shapes`.
- Otros fragmentos de terceros: [licenses/README.md](licenses/README.md).

hyperland-liminal se distribuye bajo la [GPL-3.0](LICENSE), igual que el original. **Esta es una versión modificada: los cambios se hicieron el 22 de diciembre de 2026** y se describen en el [CHANGELOG](CHANGELOG.md). Se ofrece sin garantía.
