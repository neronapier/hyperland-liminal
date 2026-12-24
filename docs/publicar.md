# Publicar una versión

Todos los pasos, en orden. Los del primer apartado se hacen una sola vez.

## Antes de la primera

1. Ensaya la firma en una máquina virtual: [Ensayarlo](repositorio.md#ensayarlo).
2. Decide el servidor de paquetes, con HTTPS. Crea la clave con `packages/clave.sh crear`: [guía paso a paso](repositorio.md#crear-la-clave-una-sola-vez). Lo secreto no se sube nunca a git, al servidor ni a GitHub.
3. En GitHub, **Settings › Advanced Security › Private vulnerability reporting › Enable**. Sin esto, el botón que menciona [SECURITY.md](../SECURITY.md) no aparece.

La clave tiene que estar **antes** de construir la imagen: los equipos instalados desde una imagen sin `liminal-keyring` no reciben versiones nuevas de los paquetes propios.

## Paquetes

4. Sube la versión en `rust/Cargo.toml` y, si han cambiado, en `os/setup/Cargo.toml`, `browser/Cargo.toml` y el `pkgver` o `pkgrel` de los demás. En el [CHANGELOG](../CHANGELOG.md), cambia «Próxima versión» por el número y la fecha.
5. Corrige los [textos que caducan antes de construir](#textos-que-caducan).
6. Confirma todo en git: `packages/build.sh` compila `HEAD` y deja fuera lo que no esté confirmado.
7. Compila y firma:

   ```bash
   packages/build.sh
   packages/clave.sh ver        # da la orden siguiente con las dos huellas
   packages/build.sh --repo <principal> <subclave>
   ```

8. Sube `packages/dist/repo/` a `https://<servidor>/liminal/`: primero `fuentes/` y los paquetes con sus `.sig`, y al final `liminal.db*` y `liminal.files*`.

## Imagen

9. En una máquina virtual con Arch, `archiso` y `grub`:

    ```bash
    sudo os/build.sh packages/dist salida
    ```

    Deja en `salida/` el `.iso` y su `.iso.sha256`. En esa máquina no entra nunca la clave.
10. Prueba **ese** archivo: arranca, instala con el disco cifrado, abre el disco con la clave de recuperación, instala un programa y vuelve a la copia. `sudo pacman -Sy` debe leer `[liminal]` sin errores de firma.
11. Comprueba que pesa menos de 2 GiB (2 147 483 648 bytes), el máximo de GitHub por archivo: `stat -c %s salida/liminal-os-*.iso`.
12. Copia los dos archivos al ordenador que tiene la clave y firma la imagen:

    ```bash
    packages/build.sh --iso <principal> <subclave> salida/liminal-os-<fecha>-x86_64.iso
    ```

    Antes comprueba la suma. Deja al lado el `.iso.sig`.

## GitHub

13. Sube la rama y la etiqueta `vX.Y.Z`, y crea la publicación con:
    - todos los `.pkg.tar.zst`, los `.src.tar.gz` y `SHA256SUMS` de `packages/dist/`. `install.sh` toma de la última publicación solo lo que usa Umbra, y los `.src.tar.gz` los pide la licencia;
    - el `.iso`, su `.iso.sha256` y su `.iso.sig`;
    - `packages/liminal-keyring/liminal.gpg`, la clave pública.
14. Descarga de la publicación esos cuatro últimos en una carpeta vacía y compruébalos:

    ```bash
    sha256sum -c liminal-os-*.iso.sha256
    gpgv --keyring ./liminal.gpg liminal-os-*.iso.sig liminal-os-*.iso
    ```

## Web y avisos

15. Rellena [`web/assets/descarga.js`](../web/assets/descarga.js):

    | Campo | Valor |
    |:--|:--|
    | `version` | La fecha del nombre del archivo, `AAAA.MM.DD` |
    | `url` | La dirección completa del `.iso` en la publicación, con `https://`. La firma y la clave se buscan en la misma carpeta |
    | `bytes` | Lo que dice `stat -c %s` |
    | `sha256` | Los 64 caracteres del `.iso.sha256` |
    | `clave` | La huella de la clave principal, 40 caracteres |

    La portada y la guía cambian solas. Si un valor falta o está mal escrito, siguen diciendo que no hay imagen.
16. Corrige los [textos que caducan al publicar](#textos-que-caducan) y confírmalos en git.
17. Sube `web/` al servidor y abre la portada y la guía: el botón «Descargar la imagen ISO» debe bajar el archivo, y la suma y la firma, coincidir con las del paso 14.

## Textos que caducan

Son verdad hoy y dejan de serlo. La búsqueda sirve para encontrar la línea.

### Antes de construir: van dentro de los paquetes y de la imagen

| Archivo | Busca | Qué poner |
|:--|:--|:--|
| `CHANGELOG.md` | `## Próxima versión` | El número y la fecha |
| `CHANGELOG.md` | `podrán usar la serie 580` | «pueden usar la serie 580 del controlador, del repositorio de Liminal OS» |
| `CHANGELOG.md` | `y el libre en las anteriores` | Añadir la serie 580 para las GTX 750, 900 y 1000 |
| `CHANGELOG.md` | `aparecerá en Programas cuando se publique` | «está en Programas» |
| `dots/.config/quickshell/ii/modules/instalador/PackagesPage.qml` | `which is not available yet` | «which is not answering». Es la clave de la traducción: cámbiala también en los catorce `translations/*.json`, con su texto |
| `dots/.config/quickshell/ii/modules/settings/system/GamesPage.qml` | `or is not available yet` | Quitar esas palabras; también en los catorce `translations/*.json` |
| `rust/src/admin/games.rs` | `o aún no está publicado` | Quitar esas palabras |

### Al publicar

| Archivo | Busca | Qué poner |
|:--|:--|:--|
| `README.md` | `Todavía no hay una imagen ISO publicada` | Enlace a la descarga, con suma y firma |
| `README.en.md` | `There is no published ISO image yet` | Lo mismo, en inglés |
| `docs/liminal-os.md` | `Todavía no hay una imagen publicada` | Enlace a la descarga |
| `docs/liminal-os.md` | `que aún no está publicado` | Las GTX 750, 900 y 1000 usan la serie 580; las anteriores, el libre |
| `docs/repositorio.md` | `Mientras no haya clave ni servidor` | Quitar la frase |
| `docs/instalacion.md` | `Los paquetes no llevan firma` | Los de GitHub siguen sin ella; los del repositorio `[liminal]` sí la llevan. Decirlo |
| `web/index.html` | `Las NVIDIA anteriores a GTX 16 y RTX 20` | Las GTX 750, 900 y 1000 usan la serie 580; las anteriores, el libre |
| `web/guia.html` | `las anteriores se quedan con el libre` | Lo mismo |
| `web/assets/descarga.js` | Los cinco valores | Paso 15 |

`web/umbra.html`, el apartado «Umbra sobre Arch» de los README y `docs/instalacion.md` describen ya la versión que se va a publicar. Hoy `install.sh` instala la 0.2.1, que no trae los fondos nuevos, la bienvenida ni `Super+F1`. Al publicar pasan a ser verdad sin tocarlos.

### Solo cuando se haya probado en un equipo físico

Quita únicamente lo que se haya probado de verdad:

| Archivo | Dónde |
|:--|:--|
| `README.md` | `Faltan por probar en equipos físicos` |
| `README.en.md` | `Still untested on physical computers` |
| `docs/liminal-os.md` | «Límites conocidos»: `sin probar en placas físicas` y `Faltan por probar en equipos físicos` |
| `CHANGELOG.md` | `faltan por probar en equipos físicos` |
| `web/index.html` | `Todavía falta probar tarjetas NVIDIA`, y `Lo que falta por probar`, en `#requisitos` |
| `web/guia.html` | `y no en equipos físicos` (`#arrancar`), `todavía no se han probado` (`#hibernar` y `#juegos`) |
