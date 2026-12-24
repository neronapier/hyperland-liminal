# Liminal OS

Un sistema completo basado en Arch Linux, con Umbra como escritorio. Si ya usas Arch y solo quieres el escritorio, mira [Instalación](instalacion.md). La web tiene una [guía con capturas](https://liminal.mi-aula.com/guia.html) para quien no conoce Linux.

Todavía no hay una imagen publicada. Cuando la haya estará en la [web](https://liminal.mi-aula.com/#descarga).

## Qué necesitas

- Un equipo de 64 bits que arranque en **UEFI**. En modo BIOS el USB arranca, pero no se puede instalar.
- 4 GiB de memoria y un disco con al menos 20 GiB libres; mejor 40 o más.
- Una memoria USB de 4 GiB. Se borra entera.
- **Secure Boot desactivado o en «Setup Mode»** para arrancar el USB, porque la imagen no lleva la firma que pide la placa. En «Setup Mode», el instalador lo deja [preparado](#arranque-seguro); si no, se puede activar después.

## Preparar el USB

1. Comprueba la descarga: `sha256sum -c liminal-os-*.iso.sha256` debe decir que coincide. Eso dice que el archivo llegó entero; quién lo hizo lo dice la [firma](#comprobar-la-firma).
2. Escribe la imagen con [Fedora Media Writer](https://github.com/FedoraQt/MediaWriter), [Rufus](https://rufus.ie) (en modo «DD») o [Ventoy](https://www.ventoy.net).
3. Reinicia y elige el USB en el menú de arranque de la placa (suele ser F8, F11 o F12).

Puedes probar el sistema sin instalar nada: lo que hagas en el USB no se guarda. Si la pantalla sale mal, elige «gráficos básicos» en su menú.

### Comprobar la firma

Junto al `.iso` se publican su firma, `.iso.sig`, y la clave pública, `liminal.gpg`. Con los tres en la misma carpeta, en cualquier Linux:

```bash
gpg --show-keys --with-fingerprint liminal.gpg     # la huella debe ser la que enseña la web
gpgv --keyring ./liminal.gpg liminal-os-*.iso.sig liminal-os-*.iso
```

La segunda orden debe decir «Firma correcta» («Good signature»). Compara la huella con la de la [web](https://liminal.mi-aula.com/guia.html#descargar), que está en otro servidor: así, quien cambiara la descarga tendría que cambiar también la web. Desde un Liminal OS ya instalado no hace falta comparar nada: la clave está en `/usr/share/pacman/keyrings/liminal.gpg`.

## Instalar

| Modo | Qué hace |
|:--|:--|
| Instalación paralela | Comparte el disco con lo que ya hay |
| Reemplazar una partición | Usa el sitio de una partición, que se borra |
| Borrar el disco | Usa el disco entero, que se borra |
| Particionado manual | Creas, borras y eliges las particiones |

Hasta que confirmes con «Instalar ahora», después del resumen, no se cambia nada.

### Junto a Windows

No tiene soporte. El instalador lo permite, y solo se ha probado con un disco que imita al de Windows, en una máquina virtual. Haz antes una copia de tus archivos. Lo más seguro es dejar el hueco **desde Windows** (Administración de discos → Reducir volumen) y elegir aquí ese espacio libre. En Windows, además:

- Desactiva el inicio rápido y apaga del todo: Mayús + «Apagar».
- Si usas BitLocker o el cifrado del dispositivo, guarda la clave de recuperación.

El instalador también puede encoger Windows, pero un corte de corriente o un fallo del disco en ese momento puede dañar sus archivos.

## Después

- **Programas** busca, instala, quita y actualiza. Antes de cada cambio guarda una copia del sistema, y se puede volver a ella desde la ventana o desde el menú de arranque. Solo con Btrfs, que es lo que se elige por defecto.
  - **Flathub.** Si buscas algo que no está en los repositorios de Arch, la misma ventana puede buscar también en Flathub; la lista (12 MB) solo se descarga cuando lo pides. Cada ficha dice de dónde viene el programa, si su autor está verificado y a qué puede acceder. Si está en los dos sitios se recomienda el de Arch, que ocupa menos, y puedes elegir el otro. Los de Flathub se instalan solo para tu cuenta, sin contraseña, y no entran en las copias del sistema.
  - **AUR.** No se ofrece: sus paquetes son guiones de desconocidos que se ejecutan con tus permisos y, al instalar, con los de administrador, y nadie los revisa antes. Quien sepa leerlos puede compilarlos a mano desde una terminal, por su cuenta.
- **Configuración** (`Super+I`) reúne red, sonido, pantallas, usuarios, juegos y lo demás.
- **Configuración › Firmware** actualiza la placa, los discos y los accesorios, si su fabricante lo publica en LVFS. Con el equipo enchufado y sin prisa: un corte a medias puede dejar un aparato inservible. Si Windows usa BitLocker, ten a mano su clave de recuperación antes de actualizar la placa.
- Al arrancar una copia desde el menú, el sistema se abre como estaba entonces y un aviso lo recuerda. Al reiniciar vuelve el de siempre, salvo que elijas «Quedarme con esta» en Programas › Copias del sistema.
- Si la interfaz se cierra por un fallo, vuelve a abrirse sola y las ventanas siguen abiertas. Al cuarto fallo en un minuto se detiene y avisa: `Ctrl+Super+R` la abre otra vez.
- La interfaz se pone al día al iniciar sesión después de actualizar, sin tocar los archivos que hayas modificado.

## Disco cifrado

Si marcas «Cifrar el sistema», el disco se abre con tu contraseña o con la **clave de recuperación** que el instalador enseña al terminar, una sola vez. Apúntala o guárdala en una memoria USB, lejos del equipo: quien la tenga puede abrir el disco.

- Al encender, escribe cualquiera de las dos. La clave se escribe en minúsculas y con sus guiones.
- **Configuración › Almacenamiento › Cifrado del disco** cambia la contraseña y crea otra clave, que anula la anterior. Sirve para hacerlo cualquiera de las dos.
- Lo nuevo se añade y se comprueba antes de quitar lo viejo, así que un corte de luz no deja el disco sin una clave que valga.
- Sin la contraseña ni la clave, los datos no se pueden recuperar.

## Hibernar

Guarda en el disco lo que hay abierto y apaga el equipo. Viene desactivado: se activa en **Configuración › Energía**, con «Permitir hibernar», y entonces aparece en el menú de sesión (`Ctrl+Alt+Supr`).

- Ocupa tanto como la memoria del equipo y 1 GiB más. Al desactivarlo se recupera el espacio. En Btrfs va en un subvolumen propio, `@liminal-swap`, que no entra en las copias del sistema. También vale con ext4, XFS y F2FS.
- La memoria comprimida (zram) se sigue usando primero, con un máximo de la mitad de la RAM: si puede ocupar más, hibernar falla con la memoria casi llena. Si al activarla era mayor, la página pide reiniciar una vez.
- Al volver, la sesión está bloqueada.
- Con el disco cifrado, lo guardado queda dentro del cifrado. Sin cifrar, quien se lleve el disco puede leerlo.
- Después de actualizar el núcleo o de volver a una copia del sistema hay que reiniciar antes de hibernar. Si con el equipo hibernado eliges una copia en el menú de arranque, arranca limpio y lo que había abierto se pierde.
- Con Windows en el mismo equipo, no abras desde allí las particiones que Liminal OS tuviera en uso al hibernar.

No hace falta tocar el gestor de arranque: systemd anota en una variable de UEFI dónde está la memoria guardada, y la borra al usarla o en el siguiente arranque normal.

## Arranque seguro

Con Secure Boot, la placa solo arranca lo que está firmado. Liminal OS usa claves propias de tu equipo, que se crean en su disco y no salen de él. No depende de la firma de Microsoft.

### Al instalar

1. En los ajustes de la placa, elige «Setup Mode», «Clear Secure Boot keys» o «Delete all keys», y guarda. Haz antes una foto de esa pantalla. Así la placa arranca el USB y acepta claves nuevas.
2. Arranca el USB. En el paso **Arranque** del instalador, marca «Activar el arranque seguro con claves de este equipo». La opción solo sale si la placa está esperando claves.
3. Al terminar, reinicia y quita el USB. La mayoría de las placas activan Secure Boot solas; si la tuya no, actívalo en sus ajustes. **Configuración › Firmware** dice cómo está.

El sistema se instala entero antes de firmar, y las claves se guardan en la placa lo último, cuando ya está todo firmado y comprobado. Si algo falla o se va la luz en ese punto, el equipo arranca igual con Secure Boot desactivado y se termina en Configuración. En «Setup Mode» la placa arranca cualquier cosa: no dejes el equipo así.

Con el disco cifrado, las claves quedan dentro del cifrado; el instalador no deja ponerlas en una partición `/var` sin cifrar. Si otro sistema sigue en el equipo, solo arrancará si lo firma Microsoft, como Windows y las distribuciones con `shim`. BitLocker puede pedir su clave de recuperación.

### Después de instalar

En **Configuración › Firmware › Arranque seguro**, paso a paso:

1. **Crear las claves y firmar el arranque.** Instala `sbctl` si falta. El equipo sigue arrancando igual con Secure Boot desactivado.
2. **Dejar que la placa acepte claves nuevas.** En sus ajustes, la opción suele llamarse «Setup Mode», «Clear Secure Boot keys» o «Delete all keys». Haz antes una foto de esa pantalla.
3. **Guardar las claves en la placa.** También se guardan las de Microsoft, porque algunas tarjetas gráficas y placas no dan imagen sin ellas, y las del fabricante si la placa las declara.
4. **Reiniciar.** Si sigue desactivado, actívalo en los ajustes de la placa.

Después no hay que hacer nada: cada cambio de núcleo, de menú, de gestor de arranque o de copia del sistema se firma solo, también el núcleo LTS. Si algo no queda firmado, se avisa antes de reiniciar y la misma página lo firma otra vez. Las claves nuevas dejan vacía la lista de programas prohibidos (dbx); la página de Firmware ofrece la actual.

Para desactivarlo, apaga antes Secure Boot en la placa y pulsa después «Dejar de firmar».

### Qué protege

| Situación | ¿Protege? |
|:--|:--|
| Alguien cambia el núcleo, su imagen de inicio o el menú en la partición de arranque | Sí: no arranca |
| Alguien arranca tu equipo con un USB sin firmar | Sí, si los ajustes de la placa tienen contraseña |
| Alguien arranca con un USB firmado por Microsoft, como el de otras distribuciones | No: sus claves siguen en la placa |
| Alguien saca el disco **sin cifrar** | No: puede leerlo, cambiar el sistema y copiar las claves |
| Un programa con permisos de administrador | No: puede firmar lo que quiera |
| Alguien repone un arranque antiguo que tú firmaste | No |

Sin [disco cifrado](#disco-cifrado) sirve de poco contra quien tenga el equipo en sus manos. Con el disco cifrado, evita que cambien el programa que te pide la contraseña.

Cómo queda cubierto cada archivo:

- **Limine**: el menú lleva la suma de cada núcleo e imagen; la suma del menú va dentro de Limine, que es lo firmado. Con Secure Boot, Limine no arranca sin ella y no deja editar el menú.
- **systemd-boot**: núcleo, imagen y opciones van juntos en un solo archivo firmado por entrada. Ocupan el doble en la partición de arranque; si no caben todas, las copias más antiguas no salen en el menú, pero se puede volver a ellas desde Programas.
- **GRUB**: el menú, el tema y los módulos van dentro del archivo firmado, y núcleo, imagen y opciones van juntos en otro, firmado para la placa y con una firma al lado para GRUB. También ocupan el doble. El menú no se puede editar. Windows no se abre desde él: usa el menú de arranque de la placa.

Los módulos que se compilan en tu equipo, como los de NVIDIA, no necesitan firma: el núcleo de Arch no la exige aunque Secure Boot esté activado. Por lo mismo, hibernar sigue funcionando.

### Por qué claves propias

La otra vía es `shim`, un cargador firmado por Microsoft que acepta después claves añadidas a mano (MOK). El de otra distribución solo confía en las claves de esa distribución: usarlo sería presentarse con su nombre y depender de sus revocaciones. Uno propio pasa por una [revisión pública](https://github.com/rhboot/shim-review) que pide una entidad legal, un certificado de validación extendida, compilaciones reproducibles y responsables de seguridad. Liminal OS no lo tiene, y por eso la imagen de instalación no está firmada.

## Límites conocidos

- La imagen no arranca con Secure Boot activado: hace falta desactivarlo o ponerlo en «Setup Mode». No hay instalación en modo BIOS.
- El arranque seguro, también al instalar, está sin probar en placas físicas: cada una guarda las claves a su manera.
- Probado en máquinas virtuales. Faltan por probar en equipos físicos las tarjetas NVIDIA, los juegos, la suspensión, la hibernación, el Wi-Fi, el Bluetooth, las impresoras, los escáneres y la actualización del firmware de una placa.
- En una máquina virtual de QEMU con placa `q35`, hibernar necesita `-action watchdog=none`: si no, su temporizador la reinicia pocos segundos después de volver.
- Las NVIDIA GTX 750, 900 y 1000 necesitan la serie 580 del controlador, que Arch ya no tiene. Está preparada en el repositorio de Liminal OS, que aún no está publicado: hasta entonces usan el controlador libre, más lento, y el instalador y Configuración › Juegos lo dicen. Las anteriores solo tienen el libre.
- systemd-boot no admite temas: su menú es texto sobre negro. Limine y GRUB llevan el nuestro.

## Publicar una versión en la web

La descarga se configura en un solo archivo, [`web/assets/descarga.js`](../web/assets/descarga.js): versión, dirección, tamaño en bytes, suma SHA-256 y huella de la clave. Mientras falte alguno, la portada y la guía dicen que todavía no hay imagen. Todos los pasos, en orden, están en [Publicar una versión](publicar.md).

## Construir la imagen

En Arch, con `archiso` y `grub`, mejor en una máquina virtual:

```bash
packages/build.sh                       # los paquetes propios, en packages/dist
sudo os/build.sh packages/dist salida   # la ISO y su suma, en salida/; la firma se hace después, en otro equipo
```

`os/setup` es el motor del instalador; su contrato con la ventana está en [su README](../os/setup/README.md).

## Licencias y código fuente

Lo nuestro es GPL-3.0. La imagen lleva además programas de Arch Linux sin modificar, cada uno con su licencia en `/usr/share/licenses`; sus recetas, que dicen de dónde sale el código de cada uno, están en [gitlab.archlinux.org](https://gitlab.archlinux.org/archlinux/packaging/packages), y las versiones antiguas, en el [archivo de Arch](https://archive.archlinux.org). La lista exacta de paquetes y versiones va dentro de la imagen, en `liminal/pkglist.x86_64.txt`. De terceros llevamos además los de [esta lista](../licenses/README.md#paquetes-que-redistribuimos), con sus cambios y su código. Liminal OS no forma parte del proyecto Arch Linux ni cuenta con su respaldo.
