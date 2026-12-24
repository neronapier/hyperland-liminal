# El repositorio de paquetes propios

Los equipos instalados reciben por aquí las versiones nuevas de `liminal`, `liminal-os` y los demás paquetes de `packages/`,
junto con las de Arch y desde la misma ventana de Programas. Mientras no haya clave ni servidor, `packages/build.sh` no compila
`liminal-keyring`, la imagen no lo lleva y el sistema instalado solo usa los repositorios de Arch.

| Pieza | Qué hace |
|---|---|
| `packages/liminal-keyring/` | Paquete con la clave **pública** y la dirección del servidor |
| `packages/build.sh --repo <huella>` | Firma cada paquete y la lista, y comprueba el resultado solo con la clave pública |
| `os/build.sh` | Mete `liminal-keyring` en la imagen si está entre los paquetes |
| `os/setup` (`own_repository`) | Añade `[liminal]` al final de `/etc/pacman.conf`, con `SigLevel = Required` |

Si el servidor propio no responde, las actualizaciones de Arch siguen llegando.

## El controlador 580 de NVIDIA

`packages/nvidia-580xx/` da tres paquetes para las GTX 750, 900 y 1000 (Maxwell, Pascal y Volta), que el controlador actual ya no
admite. Son unos 350 MB: no van en la imagen.

- **Licencia.** La de NVIDIA (punto 1.1(d)) permite distribuirlo para núcleos libres si los binarios no se modifican y la acompaña. Por
  eso no se les quitan los símbolos (`!strip`), `LICENSE` va en cada paquete y los archivos de código cambiados lo dicen en su primera línea.
- **Módulo.** Se compila en cada equipo con DKMS. Si no se puede con un núcleo nuevo, `liminal-graphics.service` arranca con nouveau.
- **Mantenimiento.** NVIDIA solo publica ya arreglos de esa serie, y durante un tiempo limitado. Con cada núcleo de Arch hay que comprobar
  que compila; con cada versión nueva, cambiar `pkgver` y la suma y revisar los tres parches.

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
