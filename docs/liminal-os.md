# Liminal OS

Un sistema completo basado en Arch Linux, con Umbra como escritorio. Si ya usas Arch y solo quieres el escritorio, mira [Instalación](instalacion.md). La web tiene una [guía con capturas](https://liminal.mi-aula.com/guia.html) para quien no conoce Linux.

Todavía no hay una imagen publicada. Cuando la haya estará en la [web](https://liminal.mi-aula.com/#descarga).

## Qué necesitas

- Un equipo de 64 bits que arranque en **UEFI**. En modo BIOS el USB arranca, pero no se puede instalar.
- 4 GiB de memoria y un disco con al menos 20 GiB libres; mejor 40 o más.
- Una memoria USB de 4 GiB. Se borra entera.
- **Secure Boot desactivado** en la placa: Liminal OS no está firmado. El instalador avisa si está activado.

## Preparar el USB

1. Comprueba la descarga: `sha256sum -c liminal-os-*.iso.sha256` debe decir que coincide.
2. Escribe la imagen con [Fedora Media Writer](https://github.com/FedoraQt/MediaWriter), [Rufus](https://rufus.ie) (en modo «DD») o [Ventoy](https://www.ventoy.net).
3. Reinicia y elige el USB en el menú de arranque de la placa (suele ser F8, F11 o F12).

Puedes probar el sistema sin instalar nada: lo que hagas en el USB no se guarda. Si la pantalla sale mal, elige «gráficos básicos» en su menú.

## Instalar

| Modo | Qué hace |
|:--|:--|
| Instalación paralela | Comparte el disco con lo que ya hay |
| Reemplazar una partición | Usa el sitio de una partición, que se borra |
| Borrar el disco | Usa el disco entero, que se borra |
| Particionado manual | Creas, borras y eliges las particiones |

Hasta que pulses «Instalar» en el resumen no se cambia nada.

### Junto a Windows

No tiene soporte. El instalador lo permite, y solo se ha probado con un disco que imita al de Windows, en una máquina virtual. Haz antes una copia de tus archivos. Lo más seguro es dejar el hueco **desde Windows** (Administración de discos → Reducir volumen) y elegir aquí ese espacio libre. En Windows, además:

- Desactiva el inicio rápido y apaga del todo: Mayús + «Apagar».
- Si usas BitLocker o el cifrado del dispositivo, guarda la clave de recuperación.

El instalador también puede encoger Windows, pero un corte de corriente o un fallo del disco en ese momento puede dañar sus archivos.

## Después

- **Programas** busca, instala, quita y actualiza. Antes de cada cambio guarda una copia del sistema, y se puede volver a ella desde la ventana o desde el menú de arranque. Solo con Btrfs, que es lo que se elige por defecto.
- **Ajustes** (`Super+I`) reúne red, sonido, pantallas, usuarios, juegos y lo demás.
- **Ajustes › Firmware** actualiza la placa, los discos y los accesorios, si su fabricante lo publica en LVFS. Con el equipo enchufado y sin prisa: un corte a medias puede dejar un aparato inservible. Si Windows usa BitLocker, ten a mano su clave de recuperación antes de actualizar la placa.
- La interfaz se pone al día al iniciar sesión después de actualizar, sin tocar los archivos que hayas modificado.

## Límites conocidos

- Sin Secure Boot, y sin instalación en modo BIOS.
- Probado en máquinas virtuales. Faltan por probar en equipos físicos las tarjetas NVIDIA, los juegos, la suspensión y la actualización del firmware de una placa.
- Las tarjetas NVIDIA anteriores a las GTX 16 y RTX 20 usan el controlador libre, más lento.
- systemd-boot no admite temas: su menú es texto sobre negro. Limine y GRUB llevan el nuestro.

## Publicar una versión en la web

La descarga se configura en un solo archivo, [`web/assets/descarga.js`](../web/assets/descarga.js): versión, dirección, tamaño en bytes y suma SHA-256. Mientras falte alguno, la portada y la guía dicen que todavía no hay imagen. Al publicar la primera, cambia también el apartado «Descarga» de los dos README y el segundo párrafo de esta página.

## Construir la imagen

En Arch, con `archiso` y `grub`, mejor en una máquina virtual:

```bash
packages/build.sh                       # los paquetes propios, en packages/dist
sudo os/build.sh packages/dist salida   # la ISO y su suma, en salida/
```

`os/setup` es el motor del instalador; su contrato con la ventana está en [su README](../os/setup/README.md).

## Licencias y código fuente

Lo nuestro es GPL-3.0. La imagen lleva además programas de Arch Linux sin modificar, cada uno con su licencia en `/usr/share/licenses`; su código está en [gitlab.archlinux.org](https://gitlab.archlinux.org/archlinux/packaging/packages) y las versiones antiguas, en el [archivo de Arch](https://archive.archlinux.org). Liminal OS no forma parte del proyecto Arch Linux ni cuenta con su respaldo.
