# Solución de problemas

## La interfaz no aparece

Abre una terminal con `Super+Enter` y ejecuta:

```bash
qs -c ii
```

Los errores se muestran en esa misma terminal. Si la interfaz ya estaba en marcha, usa antes `Ctrl+Super+R` para reiniciarla.

Comprueba también:

- Que elegiste la sesión **Hyprland**, no la de UWSM.
- Que cerraste la sesión después de instalar.
- Que `echo $ILLOGICAL_IMPULSE_VIRTUAL_ENV` devuelve una ruta terminada en `.local/state/quickshell/.venv`. La define `hypr/hyprland/env.lua`.

## Hyprland no carga la configuración

La configuración está escrita en Lua, y el proyecto original pide Hyprland 0.55 o posterior. Comprueba la versión con `hyprctl version` y los errores con `hyprctl configerrors`.

Tu `hyprland.conf` anterior, si lo había, está en `~/.config/hypr/hyprland.conf.old`.

## El instalador se detiene en un paquete

Cuando una orden falla puedes repetirla (`r`), salir (`e`) o ignorar el error (`i`). Suele ser útil instalar el paquete en otra terminal con `yay -S <paquete>` y después repetir.

El instalador se puede ejecutar varias veces. Para retomar solo un paso:

```bash
./setup install-deps
./setup install-setups
./setup install-files
```

Si no hay terminal para responder, el instalador termina en el primer error. Ejecútalo desde una terminal interactiva.

## `install.sh` da un error

| Mensaje | Causa |
|:--|:--|
| «no lo ejecutes como root ni con sudo» | Ejecútalo con tu usuario normal |
| «este instalador rápido es solo para Arch y derivadas» | No se encuentra `pacman` |
| «… es otro repositorio» | La carpeta de destino tiene otro remoto `origin`. Define `LIMINAL_DIR` |
| «… ya existe y no es un repositorio» | Mueve esa carpeta o define `LIMINAL_DIR` |

Si falla `git pull`, revisa si modificaste archivos en `~/.local/share/hyperland-liminal`.

## La interfaz está en inglés

Tu configuración regional no está en español. Elige `es_MX` en Ajustes: consulta [Idioma](personalizacion.md#idioma).

## No veo la GPU en la barra

1. Comprueba que `nvidia-smi` funciona en una terminal. AMD e Intel no son compatibles con esta función.
2. Comprueba que usas la familia `ii` con la barra horizontal.
3. Reinicia los widgets con `Ctrl+Super+R`.

Con varias GPU NVIDIA, el indicador muestra solo la primera.

## No aparece «Limpiar GPU»

Debe estar activado en Ajustes y la GPU, detectada. Además, los botones de utilidad se ocultan si la barra no tiene sitio o si `bar.verbose` está desactivado.

## «Limpiar GPU» no libera memoria

- **«No había nada que limpiar»:** ningún proceso cumple las [condiciones](personalizacion.md#botón-limpiar-gpu). Ocurre, por ejemplo, con Ollama como servicio del sistema o con programas de Python que no están en la lista.
- **«Limpieza incompleta»:** algún proceso no se cerró en unos 10 segundos. El aviso muestra sus números.

## Un juego se detiene al cambiar de espacio de trabajo

La regla incluida cubre las clases `steam_app*` y `gamescope`. Mira la clase de tu juego con `hyprctl clients` y añade una regla en `~/.config/hypr/custom/rules.lua`:

```lua
hl.window_rule({ match = { class = "^(clase-del-juego)$" }, render_unfocused = true })
```

Si ya tenías la carpeta `custom` antes de instalar, la regla original tampoco se habrá copiado.

## Aparece un aviso sobre programas en conflicto

La interfaz detecta `kded6`, `mako` y `dunst`, que compiten por la bandeja del sistema o las notificaciones, y ofrece cerrarlos.

## No funciona el teclado en pantalla o el brillo de un monitor externo

El teclado usa `ydotool`, y el brillo de monitores externos, `ddcutil`. Comprueba el servicio y los grupos:

```bash
systemctl --user status ydotool
groups
```

Deben aparecer `input` e `i2c`. Si faltan, ejecuta `./setup install-setups` y vuelve a iniciar sesión.

## No funciona el reconocimiento de texto en español

El instalador solo incluye los datos en inglés. Añade los de español:

```bash
sudo pacman -S tesseract-data-spa
```

## Recuperar la configuración anterior

Si aceptaste la copia de seguridad, está en `~/ii-original-dots-backup`.

## Informar de un fallo

Usa las [incidencias de este repositorio](https://github.com/neronapier/hyperland-liminal/issues), no las de end-4, salvo que el fallo también ocurra en el proyecto original. Incluye la salida de `qs -c ii` y la versión de Hyprland, y revisa que no contengan datos personales.
