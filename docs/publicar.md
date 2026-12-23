# Publicar una versión

Todos los pasos, en orden. Los del primer apartado se hacen una sola vez.

## Antes de la primera

1. Crea la clave principal, la subclave de cada día y la de reserva, y guarda la copia en dos memorias USB junto al certificado de revocación: [Crear la clave](repositorio.md#crear-la-clave-una-sola-vez). Lo secreto no se sube nunca a git, al servidor ni a GitHub.
2. Comprueba que `gpg -K` muestra `sec#`: la clave principal ya no está en el equipo de trabajo.
3. Decide el servidor de paquetes, con HTTPS, y escribe `liminal.gpg`, `liminal-trusted`, `liminal-revoked` y `liminal-mirrorlist` en `packages/liminal-keyring/`. Confírmalos en git.

La clave tiene que estar **antes** de construir la imagen: los equipos instalados desde una imagen sin `liminal-keyring` no reciben versiones nuevas de los paquetes propios.

## Paquetes

4. Sube la versión en `rust/Cargo.toml` y, si han cambiado, en `os/setup/Cargo.toml` y en el `pkgver` o `pkgrel` de los demás. En el [CHANGELOG](../CHANGELOG.md), cambia «Próxima versión» por el número y la fecha.
5. Confirma todo en git: `packages/build.sh` compila `HEAD` y deja fuera lo que no esté confirmado.
6. Compila y firma:

   ```bash
   packages/build.sh
   packages/build.sh --repo '<huella>'
   ```

   Para firmar con una subclave concreta, mira la nota sobre `!` en [Crear la clave](repositorio.md#crear-la-clave-una-sola-vez). Entre los paquetes de `packages/dist/` tiene que estar `liminal-keyring`.
7. Sube `packages/dist/repo/x86_64/` a `https://<servidor>/liminal/x86_64/`: primero los paquetes con sus `.sig` y al final `liminal.db*` y `liminal.files*`.

## Imagen

8. En una máquina virtual con Arch, `archiso` y `grub`:

   ```bash
   sudo os/build.sh packages/dist salida
   ```

   Deja en `salida/` el `.iso` y su `.iso.sha256`.
9. Prueba **ese** archivo: arranca, instala con el disco cifrado, abre el disco con la clave de recuperación, instala un programa y vuelve a la copia. `sudo pacman -Sy` debe leer `[liminal]` sin errores de firma.
10. Comprueba que pesa menos de 2 GiB (2 147 483 648 bytes), el máximo de GitHub por archivo: `stat -c %s salida/liminal-os-*.iso`.

## GitHub

11. Sube la rama y la etiqueta `vX.Y.Z`, y crea la publicación con:
    - todos los `.pkg.tar.zst`, los `.src.tar.gz` y `SHA256SUMS` de `packages/dist/`. `install.sh` los toma de la última publicación, y los `.src.tar.gz` los pide la licencia;
    - el `.iso` y su `.iso.sha256`.
12. Descarga el `.iso` desde la publicación y compruébalo: `sha256sum -c liminal-os-*.iso.sha256`.

## Web y avisos

13. Rellena [`web/assets/descarga.js`](../web/assets/descarga.js):

    | Campo | Valor |
    |:--|:--|
    | `version` | La fecha del nombre del archivo, `AAAA.MM.DD` |
    | `url` | La dirección completa del `.iso` en la publicación, con `https://` |
    | `bytes` | Lo que dice `stat -c %s` |
    | `sha256` | Los 64 caracteres del `.iso.sha256` |

    La portada y la guía cambian solas. Si un valor falta o está mal escrito, siguen diciendo que no hay imagen.
14. Quita los avisos de que no hay imagen:
    - [README.md](../README.md), apartado «Descarga»;
    - [README.en.md](../README.en.md), «There is no published ISO image yet»;
    - [liminal-os.md](liminal-os.md), segundo párrafo.
15. Quita de la lista de lo que falta por probar solo lo que ya se haya probado en un equipo físico. Está en `web/index.html` (`#requisitos`), en `web/guia.html` (`#arrancar`, `#hibernar` y `#juegos`), en los dos README, en [Límites conocidos](liminal-os.md#límites-conocidos) y en el CHANGELOG.
16. Sube `web/` al servidor y abre la portada y la guía: el botón «Descargar la imagen ISO» debe bajar el archivo, y la suma, coincidir con la del paso 12.
