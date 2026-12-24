# El repositorio de paquetes propios

Los equipos instalados reciben por aquí las versiones nuevas de `liminal`, `liminal-os` y los demás paquetes de `packages/`,
junto con las de Arch y desde la misma ventana de Programas. Mientras no haya clave ni servidor, `packages/build.sh` no compila
`liminal-keyring`, la imagen no lo lleva y el sistema instalado solo usa los repositorios de Arch.

| Pieza | Qué hace |
|---|---|
| `packages/liminal-keyring/` | Paquete con la clave **pública** y la dirección del servidor |
| `packages/build.sh --repo <huella>` | Firma cada paquete y la lista, y comprueba el resultado solo con la clave pública |
| `os/build.sh` | Mete `liminal-keyring` en la imagen si está entre los paquetes |
| `os/setup` (`own_repository`) | Pone `[liminal]` en `/etc/pacman.conf`, delante de `[core]`, con `SigLevel = Required` |
| `.github/workflows/arch.yml` | Cada lunes avisa si algo que ha cambiado en Arch obliga a publicar |

## El orden: delante de Arch

Entre dos paquetes con el mismo nombre, pacman usa el del primer repositorio que lo tenga, aunque el otro sea más nuevo. `[liminal]`
va el primero porque nuestros `quickshell` y `sddm` llevan correcciones que los de Arch no tienen: detrás, el siguiente que publicara
Arch las quitaría sin avisar.

- **Equipos nuevos**: lo pone el instalador.
- **Equipos ya instalados**: al instalar `liminal-keyring`, y si `[liminal]` estaba detrás, al actualizarlo. A los que se instalaron
  antes de que hubiera servidor no les llega solo. Una vez, comprobando antes la firma del paquete con la huella publicada:
  `sudo pacman -U liminal-keyring-….pkg.tar.zst` y `sudo pacman -Syu`.
- **Un equipo que ya tiene el de Arch** no vuelve a uno nuestro con un número menor. Por eso la versión es la de Arch con `.1`
  detrás: si Arch va por `0.3.2-2`, la nuestra es `0.3.2-2.1`.

### Qué puede llevar

Solo lo que sale de `packages/`: un paquete de Arch copiado aquí se quedaría viejo y taparía el suyo, con sus arreglos de seguridad.
`build.sh --repo` se niega si en `dist/` hay cualquier otro. Hoy solo `quickshell` y `sddm` se llaman igual que uno de Arch.

### Retirar uno cuando Arch traiga el arreglo

1. Comprueba que la versión de Arch lo trae, y que es mayor que la nuestra: `vercmp <la de Arch> <la nuestra>` debe dar `1`. Si es
   menor, los equipos se quedarían con la nuestra, que ya nadie recompila: espera a la siguiente.
2. Borra `packages/<paquete>/` y sus archivos de `packages/dist/`. Si es `quickshell` o `sddm`, quítalo también de
   `.github/workflows/arch.yml`.
3. Publica. En la actualización siguiente, los equipos pasan al de Arch. No hace falta ninguna orden en ellos.

### Si algo falla

| Qué pasa | Programas | `sudo pacman -Syu` |
|---|---|---|
| El servidor no responde | Actualiza Arch y avisa | Actualiza Arch: usa la última lista que bajó |
| No responde y hay algo nuestro a medio bajar, o falta un paquete de la lista | Actualiza Arch y avisa | Se para hasta que vuelva |
| Lista o paquete con una firma que no vale | No instala nada nuestro, actualiza Arch y avisa | Se para sin instalar nada |

Mientras tanto, Programas deja nuestros paquetes como están: no los cambia por los de Arch. Si pacman se para, se puede actualizar
desde Programas.

## El aviso de los lunes

`.github/workflows/arch.yml` compila `quickshell` y `sddm` con el Arch de ese día y falla, diciendo qué hacer, si:

- Arch publica una versión mayor que la nuestra, también cuando solo la ha recompilado: suele ser porque ha cambiado una biblioteca, y
  hasta que publiquemos la nuestra los equipos pueden no poder actualizar.
- El Qt de Arch no es el de `_qt` en el `PKGBUILD`. `quickshell` usa partes internas de Qt y hay que recompilarlo con cada versión. Se
  sube `pkgrel`, se pone el Qt nuevo en `_qt` y se publica.
- Dejan de compilar o de arrancar, o el módulo 580 de NVIDIA no compila con `linux` o `linux-lts`.
- Otro de nuestros paquetes ha entrado en Arch, y lo estaríamos tapando.

No tiene claves ni publica nada. GitHub avisa por correo a quien cambió por última vez el horario, y apaga los trabajos con horario a
los 60 días sin actividad en el repositorio: se vuelven a encender en la pestaña «Actions».

## El controlador 580 de NVIDIA

`packages/nvidia-580xx/` da tres paquetes para las GTX 750, 900 y 1000 (Maxwell, Pascal y Volta), que el controlador actual ya no
admite. Son unos 350 MB: no van en la imagen.

- **Licencia.** La de NVIDIA (punto 1.1(d)) permite distribuirlo para núcleos libres si los binarios no se modifican y la acompaña. Por
  eso no se les quitan los símbolos (`!strip`), `LICENSE` va en cada paquete y los archivos de código cambiados lo dicen en su primera línea.
- **Módulo.** Se compila en cada equipo con DKMS. Si no se puede con un núcleo nuevo, `liminal-graphics.service` arranca con nouveau.
- **Mantenimiento.** NVIDIA solo publica ya arreglos de esa serie, y durante un tiempo limitado. El aviso de los lunes
  comprueba que compila con los núcleos de Arch; con cada versión nueva, cambiar `pkgver` y la suma y revisar los tres parches.

## Crear la clave, una sola vez

Quien tenga esta clave puede instalar lo que quiera en todos los equipos. Se crea en un equipo de confianza, con contraseña, y
no se guarda nunca en el repositorio, en el servidor ni en un servicio de compilación.

1. La clave principal, que solo sirve para certificar, y dos subclaves: una para firmar cada día y otra de reserva, que solo se
   guarda en las copias. Los equipos conocen las dos desde el principio, y así se puede cambiar de una a otra en cualquier momento:

   ```bash
   gpg --quick-generate-key "Liminal OS (paquetes)" ed25519 cert 5y
   gpg --list-keys --with-colons "Liminal OS (paquetes)" | awk -F: '/^fpr/ {print $10; exit}'   # la huella
   gpg --quick-add-key <huella> ed25519 sign 2y   # la de cada día
   gpg --quick-add-key <huella> ed25519 sign 5y   # la de reserva
   ```

   Con varias, gpg firma con la más nueva: para elegir otra se pone su huella acabada en `!` en `--local-user` y en `--key`.

2. Copia de seguridad en dos memorias USB guardadas en sitios distintos. El certificado de revocación permite anular la clave
   aunque se pierda:

   ```bash
   gpg --armor --export-secret-keys <huella> > liminal-secreta.asc
   cp ~/.gnupg/openpgp-revocs.d/<huella>.rev liminal-revocacion.rev
   ```

3. Quitar la clave principal del equipo de trabajo, donde solo hace falta la subclave:

   ```bash
   gpg --armor --export-secret-subkeys <huella> > subclave.asc
   gpg --delete-secret-keys <huella>
   gpg --import subclave.asc && shred -u subclave.asc liminal-secreta.asc
   ```

   `gpg -K` debe mostrar `sec#`: la principal ya no está.

4. La parte pública, y el servidor, en el paquete:

   ```bash
   cd packages/liminal-keyring
   gpg --export <huella> > liminal.gpg
   echo "<huella>:4:" > liminal-trusted
   : > liminal-revoked
   echo 'Server = https://<servidor>/$repo/$arch' > liminal-mirrorlist
   ```

   Estos cuatro archivos sí se confirman en git.

## Publicar una versión

```bash
packages/build.sh                       # compila todo en packages/dist/
packages/build.sh --repo <huella>       # deja el repositorio en packages/dist/repo/x86_64/
```

Se sube la carpeta entera a `https://<servidor>/liminal/x86_64/`: primero los paquetes con sus `.sig` y al final los `liminal.db*`
y `liminal.files*`, para que nadie vea una lista con paquetes que aún no están. Cada cambio necesita subir `pkgver` o `pkgrel`:
pacman no vuelve a bajar una versión que ya tiene.

## Renovar o anular la clave

- **Va a caducar**: con la principal, `gpg --quick-set-expire <huella> 5y` y `gpg --quick-set-expire <huella> 2y '*'`. Se vuelve
  a exportar `liminal.gpg`, se sube `pkgver` de `liminal-keyring` y se publica **antes** de que caduque. Un equipo que se
  actualice después pedirá confirmar una firma que no conoce.
- **Se ha perdido la subclave o alguien la tiene**: se revoca con la principal (`gpg --edit-key <huella>`, `key 1`, `revkey`), se
  añade otra de reserva y se publica `liminal-keyring` firmado con la de reserva **que los equipos ya conocen**. Firmado con una
  recién creada, los equipos rechazan la lista entera, `liminal-keyring` incluido, y dejan de recibir versiones propias sin
  avisar: solo se arregla a mano en cada uno.
- **Se ha perdido la principal**: se crea una clave nueva, se publica `liminal-keyring` con las dos firmado todavía con la
  antigua y, en la versión siguiente, la huella antigua pasa a `liminal-revoked`.
