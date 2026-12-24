# Solución de problemas

Empieza por `liminal doctor`: indica los programas, grupos y servicios que faltan y los archivos instalados que han cambiado.

Si acabas de instalar o actualizar programas en Liminal OS y algo dejó de funcionar, [vuelve a la copia anterior](https://liminal.mi-aula.com/guia.html#volver).

## La interfaz no aparece

Si se cierra por un fallo, vuelve a abrirse sola. Tras cuatro fallos en un minuto deja de intentarlo y avisa.

Abre una terminal con `Super+Intro` y ejecuta:

```bash
qs -c ii
```

Los errores se muestran en esa misma terminal. Si la interfaz ya estaba en marcha, usa antes `Ctrl+Super+R` para reiniciarla.

Comprueba también:

- Que elegiste la sesión **Hyprland**, no la de UWSM.
- Que cerraste la sesión después de instalar.

## Hyprland no carga la configuración

La configuración está escrita en Lua, y el proyecto original pide Hyprland 0.55 o posterior. Comprueba la versión con `hyprctl version` y los errores con `hyprctl configerrors`.

Tu `hyprland.conf` anterior, si lo había, está en `~/.config/hypr/hyprland.conf.old`.

## La instalación se detiene

Los mensajes de `install.sh`:

| Mensaje | Qué hacer |
|:--|:--|
| «no lo ejecutes como root ni con sudo» | Ejecútalo con tu usuario normal |
| «solo hay paquetes para x86_64» o «este instalador es solo para Arch Linux» | Tu sistema no es compatible |
| «no se pudo descargar …» o «no se pudieron descargar los paquetes» | Comprueba la conexión y repite |
| «los paquetes no coinciden con SHA256SUMS…» | La descarga está dañada o incompleta. Repite; si vuelve a pasar, [avisa](#informar-de-un-fallo). No se ha instalado nada |
| «la actualización del sistema quedó a medias…» | **No reinicies.** Corrige el error de `pacman` y ejecuta la orden que indica el mensaje |
| «pacman no completó la instalación…» | Resuelve el error que muestra `pacman` y repite. Si pregunta por paquetes antiguos en conflicto, responde que sí |
| «los paquetes están instalados, pero falló la configuración…» | Sigue con `liminal install` |

Los de `liminal install`:

| Mensaje | Qué hacer |
|:--|:--|
| «cancelado; no se ha cambiado nada» | Respondiste que no o no había terminal para responder. Repite, o usa `--force` para que no pregunte |
| «opción desconocida» | Puede ser una del instalador anterior, como `--skip-sysupdate`. Mira `liminal install --help` |
| «ya hay otra instalación en marcha» | Espera a que termine la otra |
| «… es una carpeta y debería ser un archivo…» | Mueve esa carpeta y repite |
| «Han fallado estas órdenes…» | Corrige la causa y ejecuta `liminal install --skip-allfiles` |

`liminal install` se puede repetir. Con `--skip-allsetups` solo copia archivos y con `--skip-allfiles` solo hace los cambios del sistema.

Si `liminal update` dice que «no consta una instalación completa», ejecuta antes `liminal install`.

## La interfaz está en inglés

Tu configuración regional no está en español. Elige `es_MX` en Configuración: consulta [Idioma](personalizacion.md#idioma).

## No veo la GPU en la barra

1. Comprueba que `nvidia-smi` funciona en una terminal. AMD e Intel no son compatibles con esta función.
2. Comprueba que usas la familia `ii` con la barra horizontal.
3. En un portátil con dos tarjetas, el indicador desaparece mientras la NVIDIA duerme.
4. Reinicia los widgets con `Ctrl+Super+R`.

Con varias GPU NVIDIA, el indicador muestra solo la primera.

## No aparece «Limpiar GPU»

Debe estar activado en Configuración y la GPU, detectada. Además, los botones de utilidad se ocultan si la barra no tiene sitio o si `bar.verbose` está desactivado.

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

Debe aparecer `i2c`. Si falta, ejecuta `liminal install --skip-allfiles` y vuelve a iniciar sesión.

## No funciona el reconocimiento de texto en español

La instalación solo incluye los datos en inglés. Añade los de español:

```bash
sudo pacman -S tesseract-data-spa
```

## Liminal OS no arranca

Se arregla desde el USB de instalación, sin escribir órdenes:

1. Enciende el equipo con el USB. Si usas Secure Boot, desactívalo mientras tanto en los ajustes de la placa.
2. En el instalador, pulsa **Reparar un sistema**, elige el tuyo y, si está cifrado, escribe la contraseña del disco o la clave de recuperación.
3. Verás qué le pasa y qué se va a hacer. Hasta que pulsas **Reparar** no cambia nada.
4. Si una actualización se cortó o faltan archivos, ahí mismo puedes volver a una copia anterior del sistema, si el disco usa Btrfs.

Rehace el núcleo, su imagen de inicio, el gestor de arranque y la entrada en la lista de la placa, y lo firma si usabas Secure Boot. Sirve también después de cambiar la placa o de pasar el disco a otro equipo. No formatea nada ni toca `/home`.

Lo que no arregla:

- **La partición de arranque ya no existe o está dañada**, o el sistema de archivos no se puede abrir: lo dice y no sigue. Copia tus archivos a otro disco, desde Archivos, e instala otra vez.
- **El disco está fallando**: avisa antes de escribir. Copia tus archivos primero.
- **Faltan programas del sistema** y no hay internet ni una copia a la que volver.

Si falla, el botón **Guardar en un USB** guarda el registro sin tu nombre, contraseñas ni direcciones, para [pedir ayuda](#informar-de-un-fallo). El mismo registro queda en `/var/log/liminal-reparacion.log` del sistema reparado.

## Liminal OS no arranca con Secure Boot

La placa dice «Access Denied», «Security Violation» o «Invalid signature», o vuelve a sus ajustes:

1. Entra en los ajustes de la placa (`Supr`, `F2` o `F10` al encender) y desactiva **Secure Boot**. No hace falta borrar las claves.
2. Arranca Liminal OS y abre **Configuración › Firmware › Arranque seguro**.
3. Pulsa «Firmar otra vez» si aparece, y vuelve a activar Secure Boot en la placa.

Otros casos:

- **«Blake2b hash … does not match»** (Limine) o **«bad signature»** (GRUB): un núcleo o su imagen ha cambiado sin firmarse. Desactivar Secure Boot no basta, porque lo comprueba el propio menú. Elige «Volver a una copia anterior» u otro núcleo, y pulsa «Firmar otra vez». Desde una copia, vuelve a ella en Programas. Si no has sido tú, puede que alguien haya tenido el equipo.
- **No arranca ninguna entrada del menú**: desactiva Secure Boot, arranca con el USB de instalación y [repara el sistema desde él](#liminal-os-no-arranca): también lo firma otra vez.
- **No hay imagen al encender** después de guardar las claves: restablece los ajustes de la placa, con su opción de fábrica o quitándole la pila, y deja Secure Boot desactivado.
- **La placa no guarda las claves**: tiene que estar en modo de configuración («Setup Mode»). Algunas piden además una contraseña de administrador o elegir «Custom» en lugar de «Standard».
- **Actualizar la placa borra las claves** en algunos modelos: desactiva Secure Boot, repite los pasos de la página y actívalo.
- **El USB de instalación no arranca**: no está firmado. Desactiva Secure Boot mientras lo usas, o pon la placa en «Setup Mode» si vas a instalar con arranque seguro.
- **El instalador no ofrece el arranque seguro**: la placa no está esperando claves. Elige en ella «Setup Mode» y vuelve a arrancar el USB. Borrar solo una parte de las claves no basta: tiene que quitarse la «Platform Key» (PK).
- **«La placa no ha guardado las claves»** al instalar: Liminal OS está instalado y firmado. Deja Secure Boot desactivado, arranca y repite «Guardar las claves» en **Configuración › Firmware**. Si vuelve a fallar, restablece los ajustes de la placa o actualiza su firmware.

Desde una terminal:

```bash
bootctl status                 # «Secure Boot: enabled (user)»
liminal system secure-boot     # lo que sabe Liminal OS
```

## Volver al diálogo de abrir y guardar de KDE

Pon esta línea en la sección `[preferred]` de `~/.config/xdg-desktop-portal/hyprland-portals.conf`, en lugar de la que empieza igual, y vuelve a iniciar sesión:

```ini
org.freedesktop.impl.portal.FileChooser = kde
```

## Recuperar la configuración anterior

La copia de la primera instalación está en `~/ii-original-dots-backup`, y las posteriores, en `~/.local/state/hyperland-liminal/backups`. No las hay si usaste `--skip-backup`. Al desinstalar, `liminal uninstall` ofrece recuperar la primera.

## Informar de un fallo

Usa las [incidencias de este repositorio](https://github.com/neronapier/hyperland-liminal/issues), no las de end-4, salvo que el fallo también ocurra en el proyecto original. Incluye la salida de `liminal doctor` y la de `qs -c ii`, y revisa que no contengan datos personales.

Si el fallo permite atacar un equipo, no lo cuentes ahí: avisa en privado como explica [SECURITY.md](../SECURITY.md).
