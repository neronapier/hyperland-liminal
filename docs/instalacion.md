# Instalar Umbra sobre Arch

Esta página es para añadir el escritorio a un Arch que ya usas. El sistema completo está en [Liminal OS](liminal-os.md).

## Requisitos

- Arch Linux o una derivada, en x86_64.
- Un usuario normal con permiso para usar `sudo`. La instalación se niega a ejecutarse como root.
- Conexión a internet y `curl`.
- Los controladores de tu GPU ya instalados: aquí no se gestionan.

La instalación completa está probada en una máquina virtual con Arch recién instalado. La descarga ronda los 650 MiB y ocupa unos 2,7 GiB.

## Instalación rápida

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

La orden funciona en bash, zsh y fish. Las [opciones](#opciones) van al final, después de `--`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)" -- --core
```

## Qué hace la instalación

**1. Paquetes** (`install.sh`)

- Descarga a una carpeta temporal, de la [última publicación](https://github.com/neronapier/hyperland-liminal/releases/latest), `liminal` y los paquetes propios que necesita, y los compara con la lista `SHA256SUMS`. Lo que es solo de Liminal OS y los controladores de NVIDIA no se descargan. Si alguno no coincide, termina sin instalar nada.
- Actualiza el sistema e instala los paquetes en una sola operación, con `sudo pacman -Syu`. No se puede omitir, porque Arch no admite actualizaciones parciales. Las demás dependencias salen de los repositorios oficiales. Si vienes de illogical-impulse, `pacman` pregunta si quieres retirar los paquetes antiguos en conflicto: responde que sí.

Los paquetes propios son `liminal` y los que Arch no tiene en sus repositorios: `bibata-modern-classic`, `breeze-plus`, `darkly`, `microtex`, `mpvpaper`, `otf-space-grotesk`, `ttf-google-sans-flex`, `ttf-readex-pro`, `ttf-twemoji` y `wlogout`. También `quickshell`, compilado de nuevo con el Qt actual. No se usa AUR ni se compila nada en tu equipo.

La suma SHA-256 detecta descargas dañadas o incompletas. Como la lista viene del mismo sitio que los paquetes, no protege si alguien se hace con el control del repositorio. Los paquetes no llevan firma de `pacman`.

**2. Archivos** (`liminal install`)

Muestra cuántos archivos va a crear, sustituir y retirar, y dónde guardará la copia. Pregunta «¿Copiar los archivos?» y, si respondes que no, termina sin cambiar tu configuración.

**3. Sistema** (`liminal install`)

Enumera las órdenes que faltan por hacer y pregunta «¿Hacerlos?». Son estas:

- Crear el grupo `i2c` si no existe y añadir tu usuario a `video` e `i2c`.
- Con systemd, cargar el módulo `i2c-dev` al arrancar y activar los servicios `ydotool` (de usuario) y `bluetooth`.
- Cambiar la fuente y el modo oscuro de las aplicaciones GTK y, si no se copia `kdeglobals`, el estilo de las aplicaciones Qt.

`liminal install` se puede repetir las veces que haga falta. Para ver antes lo que haría, usa `liminal install --dry-run`.

## Qué se sobrescribe

| Destino | Qué ocurre |
|:--|:--|
| `~/.config/quickshell` | Se sustituye **entera**, incluidas otras configuraciones de Quickshell que tengas dentro |
| `~/.config/hypr/hyprland` | Se sustituye entera |
| `~/.config/hypr/hyprland.lua` | Se sobrescribe |
| `~/.config/hypr/hyprland.conf` | Se renombra a `hyprland.conf.old` |
| `hyprlock.conf` e `hypridle.conf` | En la primera instalación, los tuyos pasan a `.old`. En las siguientes, si los has modificado, se conservan y la versión nueva se guarda como `.new` |
| `~/.config/hypr/custom` | Solo se copia si no existe |
| `~/.config/fish` | Se sustituye, salvo `conf.d` |
| `~/.config/fontconfig` | Se sustituye entera |
| `foot`, `fuzzel`, `kitty`, `Kvantum`, `matugen`, `mpv`, `wlogout`, `xdg-desktop-portal`, `zshrc.d` y `kde-material-you-colors`, en `~/.config` | Se sustituyen enteras |
| `kdeglobals`, `dolphinrc`, `konsolerc`, `darklyrc`, `starship.toml` y los archivos `*-flags.conf` de Chrome, Code y Thorium, en `~/.config` | Se sobrescriben |
| `konsole`, `icons` y `dbus-1`, en `~/.local/share` | Se añaden o sobrescriben los archivos del proyecto; los demás se quedan |

«Se sustituye entera» significa que también se borran los archivos que no están en el proyecto.

### Copias de seguridad

Antes de sustituir o borrar un archivo tuyo se guarda una copia, salvo con `--skip-backup`:

- La primera vez, en `~/ii-original-dots-backup`.
- Después, en `~/.local/state/hyperland-liminal/backups/<fecha>`.

Los archivos instalados que no has modificado no se copian. Una copia existente nunca se sobrescribe.

### Enlaces simbólicos

Si alguna de esas carpetas es un enlace a otra dentro de tu carpeta personal, los cambios se hacen en el destino, con un aviso. Si el enlace sale de tu carpeta personal, se pregunta antes; con `--force` se omite, salvo que añadas `--follow-links`.

## Opciones

De `liminal install`:

| Opción | Efecto |
|:--|:--|
| `-h`, `--help` | Muestra la ayuda |
| `-f`, `--force` | No pregunta nada |
| `-F`, `--firstrun` | Actúa como si fuera la primera instalación |
| `--dry-run` | Muestra lo que haría, sin cambiar nada |
| `--core` | Equivale a `--skip-fish --skip-fontconfig --skip-miscconf` |
| `--skip-fish` | No copia la configuración de Fish |
| `--skip-fontconfig` | No copia la de fontconfig |
| `--skip-miscconf` | No copia la de los demás programas (todo menos Quickshell, Hyprland, Fish, fontconfig y los iconos) |
| `--skip-quickshell` | No copia la de Quickshell |
| `--skip-hyprland` | No copia la de Hyprland |
| `--skip-hyprland-entry` | No copia `hyprland.lua` |
| `--skip-backup` | No guarda copia de lo que sustituye |
| `--skip-allfiles` | Omite los archivos |
| `--skip-allsetups` | Omite los cambios en el sistema |
| `--fontset <nombre>` | Usa otro conjunto de fuentes (hay uno: `ar`) |
| `--follow-links` | Escribe también a través de enlaces que salen de tu carpeta personal |

`install.sh` pasa a `liminal install` todo lo que pongas después de `--`, así que las opciones no evitan la instalación de los paquetes, ni siquiera `--help` o `--dry-run`. Si `liminal` ya está instalado, puedes usarlo directamente.

## Después de instalar

1. Cierra la sesión. Así se aplican también los grupos nuevos.
2. En la pantalla de acceso elige **Hyprland**. **No elijas la sesión UWSM.**
3. En el primer inicio se aplica el fondo predeterminado y se abre la ventana de bienvenida.
4. Pulsa `Super+F1` para ver los atajos y `Super+I` para abrir los ajustes.

`liminal doctor` comprueba programas, grupos, servicios y archivos.

## Actualizar

Repite la orden de instalación rápida, sin opciones. Actualiza los paquetes y ejecuta `liminal update`, que:

- sustituye los archivos que siguen como se instalaron;
- conserva los que has modificado o borrado y, si hay una versión nueva de uno modificado, la guarda al lado con la terminación `.new` para que la compares;
- respeta las opciones `--skip-*` de la última instalación.

`liminal update --dry-run` muestra los cambios sin hacerlos.

Para que todo vuelva a quedar como en la tabla de [qué se sobrescribe](#qué-se-sobrescribe), ejecuta `liminal install`. Los cambios que hayas hecho en `~/.config/quickshell` o `~/.config/hypr/hyprland` se sustituyen, con copia previa; `~/.config/hypr/custom` y `~/.config/illogical-impulse/config.json` se conservan.

## Desinstalar

Hazlo en este orden, y mejor desde otro escritorio o una consola de texto, porque el segundo paso puede retirar Hyprland.

**1. Archivos y ajustes**

```bash
liminal uninstall
```

- Borra los archivos instalados que no has modificado y conserva los demás, con una lista. `--dry-run` la muestra sin borrar nada.
- Propone revertir, uno a uno, los cambios que hizo en el sistema: grupos, servicios, `i2c-dev`, fuente y modo oscuro. Omite los que necesites para otras cosas.
- Ofrece recuperar de `~/ii-original-dots-backup` los archivos que ahora no existen. Con `--restore` los recupera sin preguntar.

No borra `~/.config/illogical-impulse/config.json` ni las copias de seguridad, y no deshace los cambios de nombre a `.old`.

**2. Paquetes**

```bash
sudo pacman -Rns liminal bibata-modern-classic breeze-plus darkly microtex mpvpaper \
  otf-space-grotesk ttf-google-sans-flex ttf-readex-pro \
  ttf-twemoji wlogout
```

`pacman` retira también las dependencias que no use nadie más y que no hayas instalado por tu cuenta. Revisa la lista antes de aceptar: puede incluir Hyprland o Quickshell.

## Compilar desde el código

### Solo el programa

```bash
sudo pacman -S --needed base-devel git rust
git clone https://github.com/neronapier/hyperland-liminal.git
cd hyperland-liminal/rust
cargo build --release --locked
cargo test --release --locked
```

El resultado es `rust/target/release/liminal`. Para probarlo con los archivos del repositorio en vez de los de `/usr/share/hyperland-liminal`, desde la raíz del repositorio:

```bash
LIMINAL_SHARE="$PWD" rust/target/release/liminal install --dry-run
```

La interfaz llama a `liminal` por su nombre, así que para usarla el programa debe estar en una carpeta del `PATH`.

### Todos los paquetes

```bash
packages/build.sh
LIMINAL_RELEASE_URL=packages/dist ./install.sh
```

`build.sh` descarga un Arch mínimo en `~/.cache/liminal-build/pkg`, compila dentro de él sin permisos de root y deja los paquetes y su `SHA256SUMS` en `packages/dist/`. Usa el último commit, no los cambios sin confirmar. Necesita `unshare` y un rango para tu usuario en `/etc/subuid` y `/etc/subgid`. Con nombres de paquetes como argumentos, prepara solo esos.
