# Instalación

## Requisitos

- Arch Linux o una derivada, en x86_64.
- Un usuario normal con permiso para usar `sudo`. El instalador se niega a ejecutarse como root.
- Conexión a internet y `curl`. Si falta `git`, el script lo instala.
- Los controladores de tu GPU ya instalados: el instalador no los gestiona.

## Instalación rápida

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

La orden funciona en bash, zsh y fish. Las opciones van al final, después de `--`:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)" -- --core --skip-sysupdate
```

El script clona el repositorio en `~/.local/share/hyperland-liminal` (o lo actualiza si ya está) y ejecuta `./setup install` con las opciones que añadas. Para usar otra carpeta, define `LIMINAL_DIR`:

```bash
LIMINAL_DIR=~/liminal bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
```

## Instalación manual

```bash
git clone https://github.com/neronapier/hyperland-liminal.git
cd hyperland-liminal
./setup install
```

Conserva la carpeta: la necesitas para actualizar y desinstalar.

## Qué hace el instalador

Pregunta si quieres confirmar cada orden. Con `y` (la opción predeterminada) muestra cada una y espera tu respuesta; con `n` las ejecuta seguidas. Después sigue tres pasos, que también se pueden lanzar por separado.

**1. Dependencias** (`./setup install-deps`)

- Retira paquetes obsoletos, entre ellos las variantes `-git` de Quickshell, Hyprland y sus herramientas.
- Actualiza el sistema con `pacman -Syu`, salvo que uses `--skip-sysupdate`.
- Instala `yay` si falta.
- Instala las dependencias en una sola transacción y crea los metapaquetes `illogical-impulse-*`, que sirven para seguirlas y desinstalarlas.
- Compila MicroTeX y descarga el cursor Bibata desde GitHub.

La mayoría de los paquetes viene de los repositorios oficiales. Estos no están en ellos y se obtienen de AUR, salvo que tu distribución los incluya: `breeze-plus`, `darkly-bin`, `gtksourceviewmm`, `otf-space-grotesk`, `qt6-avif-image-plugin`, `ttf-readex-pro`, `ttf-rubik-vf`, `ttf-twemoji` y `wlogout`.

**2. Permisos y servicios** (`./setup install-setups`)

- Crea un entorno de Python 3.12 en `~/.local/state/quickshell/.venv`.
- Añade tu usuario a los grupos `video`, `i2c` e `input`.
- Con systemd, carga el módulo `i2c-dev` al arrancar y activa los servicios `ydotool` (de usuario) y `bluetooth`.
- Cambia la fuente, el modo oscuro y el estilo de las aplicaciones Qt.

**3. Archivos** (`./setup install-files`)

- Ofrece una copia de seguridad en `~/ii-original-dots-backup`.
- Copia la configuración.
- Descarga la fuente Google Sans Flex si no está instalada.

## Qué se sobrescribe

| Destino | Qué ocurre |
|:--|:--|
| `~/.config/quickshell` | Se sustituye **entera**, incluidas otras configuraciones de Quickshell que tengas dentro |
| `~/.config/hypr/hyprland` | Se sustituye entera |
| `~/.config/hypr/hyprland.lua` | Se sobrescribe |
| `~/.config/hypr/hyprland.conf` | Se renombra a `hyprland.conf.old` |
| `hyprlock.conf` e `hypridle.conf` | En la primera instalación, los tuyos pasan a `.old`. En las siguientes se conservan y la versión nueva se guarda como `.new` |
| `~/.config/hypr/custom` | Solo se copia si no existe |
| `~/.config/fish` | Se sustituye, salvo `conf.d` |
| `~/.config/fontconfig` | Se sustituye entera |
| `foot`, `fuzzel`, `kitty`, `Kvantum`, `matugen`, `mpv`, `wlogout`, `xdg-desktop-portal`, `zshrc.d` y `kde-material-you-colors`, en `~/.config` | Se sustituyen enteras |
| `kdeglobals`, `dolphinrc`, `konsolerc`, `darklyrc`, `starship.toml` y los archivos `*-flags.conf` de Chrome, Code y Thorium, en `~/.config` | Se sobrescriben |

«Se sustituye entera» significa que también se borran los archivos que no están en el repositorio.

La copia de seguridad guarda los elementos de `~/.config` y `~/.local/share` que coinciden con los del repositorio. Si eliges no confirmar cada orden, solo se hace cuando `~/ii-original-dots-backup` todavía no existe.

## Opciones

| Opción | Efecto |
|:--|:--|
| `-h`, `--help` | Muestra la ayuda |
| `-f`, `--force` | No pide confirmaciones |
| `-F`, `--firstrun` | Actúa como si fuera la primera instalación |
| `-c`, `--clean` | Borra antes la carpeta `cache` del repositorio |
| `-s`, `--skip-sysupdate` | No ejecuta `pacman -Syu` |
| `--core` | Equivale a `--skip-plasmaintg --skip-fish --skip-miscconf --skip-fontconfig` |
| `--skip-plasmaintg` | No instala `plasma-browser-integration` |
| `--skip-fish` | No copia la configuración de Fish |
| `--skip-fontconfig` | No copia la de fontconfig |
| `--skip-miscconf` | No copia la de los demás programas (todo menos Quickshell, Hyprland, Fish y fontconfig) |
| `--skip-quickshell` | No copia la de Quickshell |
| `--skip-hyprland` | No copia la de Hyprland |
| `--skip-hyprland-entry` | No copia `hyprland.lua` |
| `--skip-backup` | No ofrece copia de seguridad |
| `--skip-allgreeting` | Omite la presentación |
| `--skip-alldeps` | Omite el paso 1 |
| `--skip-allsetups` | Omite el paso 2 |
| `--skip-allfiles` | Omite el paso 3 |
| `--fontset <nombre>` | Usa un conjunto de fuentes de `dots-extra/fontsets` (hay uno: `ar`) |

**`--exp-files` no es compatible:** está averiada también en el proyecto original. No la uses, aunque aparezca en la ayuda.

`--via-nix` (experimental) e `--ignore-outdate` (solo afecta a Fedora y Gentoo) se heredan del original y no se han probado aquí.

## Después de instalar

1. Cierra la sesión. Así se aplican también los grupos nuevos.
2. En la pantalla de acceso elige **Hyprland**. **No elijas la sesión UWSM**: el propio instalador lo advierte.
3. En el primer inicio se aplica el fondo predeterminado y se abre la ventana de bienvenida.
4. Pulsa `Super+/` para ver los atajos y `Super+I` para abrir los ajustes.

## Actualizar

Repite la orden de instalación rápida. Hace `git pull` y vuelve a ejecutar el instalador, con lo que se sobrescribe todo lo indicado en la tabla anterior.

Se conservan `~/.config/hypr/custom` y `~/.config/illogical-impulse/config.json`. En cambio, se pierden los cambios hechos directamente en `~/.config/quickshell` o `~/.config/hypr/hyprland`, incluidos los ajustes de Hyprland que la interfaz guarda en `hyprland/shellOverrides/main.lua`.

Si has modificado archivos dentro del repositorio, `git pull` puede fallar. Guarda antes tus cambios con `git stash`.

Hay una alternativa heredada y experimental, que copia solo lo que ha cambiado y pregunta ante cada conflicto:

```bash
./setup exp-update --dry-run   # simula la actualización
./setup exp-update
```

`./setup exp-merge` no sirve tal cual en este repositorio: necesita un remoto `upstream` y un historial que pueda avanzar directamente desde él.

## Desinstalar

```bash
cd ~/.local/share/hyperland-liminal
./setup uninstall
```

El desinstalador es del proyecto original, que advierte de que no revierte todo con precisión.

1. **Archivos.** Borra los que figuran en `~/.config/illogical-impulse/installed_listfile`. La lista incluye archivos que sustituyeron a los tuyos y los de `hypr/custom` que copió el instalador, aunque los hayas editado. Pulsa `v` para verla o `e` para editarla antes de confirmar con `y`. Después ofrece borrar carpetas vacías de `~/.config`.
2. **Permisos.** Propone quitar tu usuario de `video`, `i2c` e `input`. Omite los que necesites para otras cosas.
3. **Paquetes.** Elimina los metapaquetes y las dependencias que nadie más use, con `yay -Rns`. Revisa cada lista antes de aceptar.

No elimina el entorno de Python, los ajustes de `config.json` ni la carpeta del repositorio, y tampoco desactiva `ydotool` ni `bluetooth`. Para recuperar tu configuración anterior, copia lo que necesites desde `~/ii-original-dots-backup`.

## Otras distribuciones

`sdata/dist-fedora`, `sdata/dist-gentoo` y `sdata/dist-nix` se heredan del original. No se han probado aquí ni reciben los cambios de dependencias hechos para Arch. `install.sh` no funciona en ellas.
