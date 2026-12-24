# El repositorio de paquetes propios

Los equipos instalados reciben por aquí las versiones nuevas de `liminal`, `liminal-os` y los demás paquetes de `packages/`,
junto con las de Arch y desde la misma ventana de Programas. Mientras no haya clave ni servidor, `packages/build.sh` no compila
`liminal-keyring`, la imagen no lo lleva y el sistema instalado solo usa los repositorios de Arch.

| Pieza | Qué hace |
|---|---|
| `packages/liminal-keyring/` | Paquete con la clave **pública** y la dirección del servidor |
| `packages/clave.sh` | Crea la clave, la guarda en dos memorias USB y la cambia o renueva |
| `packages/build.sh --repo <principal> <subclave>` | Firma cada paquete y la lista, y comprueba el resultado solo con la clave pública |
| `packages/build.sh --iso <principal> <subclave> <imagen.iso>` | Firma la imagen, fuera de la máquina que la construyó |
| `packages/ensayo-firma.sh` | Ensaya todo esto con claves de usar y tirar, en una máquina virtual |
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
| El servidor no responde | Actualiza Arch y avisa | Actualiza Arch con la última lista nuestra que bajó; si nunca bajó una, se para |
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

Quien tenga esta clave puede instalar lo que quiera en todos los equipos con Liminal OS. Por eso son tres, y solo una vive en tu
ordenador:

| Clave | Para qué | Dónde está | Dura |
|---|---|---|---|
| Principal | Autorizar y anular las otras dos | Solo en las dos memorias USB | 5 años |
| De cada día | Firmar los paquetes y la imagen | En tu ordenador, y en las memorias | 2 años |
| De reserva | Sustituir a la de cada día si te la roban | Solo en las dos memorias USB | 5 años |

Los equipos conocen las tres desde el principio. Así se puede pasar a la de reserva cualquier día sin que nadie tenga que hacer nada.

**Prepara** dos memorias USB vacías que no vayas a usar para nada más, papel y bolígrafo, y dos contraseñas de cuatro palabras al azar o más:

- la **de las memorias**, que casi nunca usarás. Va en el papel;
- la **de cada día**, que escribirás al firmar.

**Hazlo así:**

1. Conecta las dos memorias y ábrelas en Archivos, para que el sistema las monte. En la barra de direcciones verás la carpeta de cada una,
   algo como `/run/media/<usuario>/<memoria>`.
2. En la carpeta del repositorio, con tu usuario normal:

   ```bash
   packages/clave.sh crear /run/media/<usuario>/<memoria 1> /run/media/<usuario>/<memoria 2>
   ```

   Pide las dos contraseñas y tarda unos segundos. La clave se crea en la memoria del ordenador, nunca en su disco. Antes de terminar
   comprueba que cada copia se lee bien y firma.
3. Expulsa las memorias y guárdalas en **dos edificios distintos**. El papel, en un tercer sitio: junto a una memoria, no protege nada.
4. Escribe la dirección del servidor y confirma en git los cuatro archivos públicos:

   ```bash
   echo 'Server = https://<servidor>/$repo/$arch' > packages/liminal-keyring/liminal-mirrorlist
   git add packages/liminal-keyring
   git commit -m "Clave pública y servidor de los paquetes"
   ```

**Qué queda en cada sitio:**

| Sitio | Qué hay |
|---|---|
| Cada memoria USB, carpeta `liminal-clave` | `principal.asc` (la clave entera, cifrada), `revocacion.rev`, la parte pública y un `LEEME.txt` que lo explica |
| Papel | La contraseña de las memorias |
| Tu ordenador (`~/.gnupg`) | Solo la de cada día, cifrada con su contraseña |
| Git | Solo la parte pública |

Nada de las memorias se copia al ordenador, a la nube, a git ni al servidor. `packages/clave.sh ver` enseña cuándo caduca cada una y las órdenes
para firmar, ya escritas; también falla si en el ordenador hay algo más que la de cada día.

**Una vez al año**, conecta cada memoria y comprueba que se abre. Las memorias USB guardadas durante años pueden perder datos.

## Publicar una versión

```bash
packages/build.sh                                  # compila todo en packages/dist/
packages/clave.sh ver                              # da la orden siguiente con las dos huellas
packages/build.sh --repo <principal> <subclave>    # deja el repositorio en packages/dist/repo/
```

`--repo` se niega a firmar si la subclave está anulada, ha caducado o no la conocen los equipos, y si en el ordenador están también la principal
o la de reserva.

Se sube a `https://<servidor>/liminal/`: `fuentes/`, que es el código que piden las licencias, y `x86_64/`. De esta, primero los paquetes con sus
`.sig` y al final los `liminal.db*` y `liminal.files*`, para que nadie vea una lista con paquetes que aún no están. Cada cambio necesita subir
`pkgver` o `pkgrel`: pacman no vuelve a bajar una versión que ya tiene.

## Si algo va mal

En todos los casos, después se confirma `packages/liminal-keyring` en git, se compila y se publica: `packages/build.sh`,
`packages/build.sh --repo …` y subir. Los guiones ya cambian la versión de `liminal-keyring`.

| Qué ha pasado | Qué haces |
|---|---|
| Te roban el ordenador, entra un virus o crees que alguien tiene la de cada día | `packages/clave.sh cambiar <usb 1> <usb 2>`, **hoy mismo**, desde un ordenador limpio |
| Según `clave.sh ver`, a la de cada día le quedan menos de seis meses | `packages/clave.sh renovar <usb 1> <usb 2>` y publicar **antes** de la fecha antigua |
| Se te pasó la fecha de la de cada día | `packages/clave.sh cambiar <usb 1> <usb 2>`: los equipos ya conocen la de reserva y siguen actualizándose solos |
| Ordenador nuevo | `packages/clave.sh diaria <usb>` |
| Olvidas la contraseña de cada día | `gpg --batch --yes --delete-secret-keys "<subclave>!"` y después `packages/clave.sh diaria <usb>` |
| Pierdes una memoria | Copia la carpeta `liminal-clave` de la otra a una nueva. Si pudo encontrarla alguien, y la contraseña estaba con ella, es el caso siguiente |
| Alguien tiene una memoria y su contraseña | Esa clave ya no sirve: hay que [empezar con otra](#empezar-con-otra-clave) |
| Pierdes las dos memorias o la contraseña del papel | Lo mismo, con calma: la de cada día sigue valiendo hasta que caduque |

**Lo que un cambio no arregla.** Mientras un equipo no se actualice, sigue aceptando lo que firme el ladrón. Para aprovecharlo necesita además
entrar en tu servidor: si pudo hacerlo, cambia también esas contraseñas.

**Un equipo que lleva años apagado** puede no reconocer la clave renovada. pacman dice entonces que la firma ha caducado o que su confianza es
desconocida. Se arregla en ese equipo instalando a mano el `liminal-keyring` más reciente, descargado del servidor con el navegador:

```bash
sudo rm -f /var/lib/pacman/sync/liminal.db*   # la lista rechazada: con ella, pacman no instala nada
sudo pacman -U ~/Descargas/liminal-keyring-*-any.pkg.tar.zst
```

### Empezar con otra clave

No hay orden para esto, porque pide decidir con calma. En resumen:

1. Si alguien puede usar la clave, para el servidor: mientras no haya lista que descargar, nadie puede repartir nada.
2. Guarda `liminal.gpg` y mueve los archivos públicos fuera de `packages/liminal-keyring/`; crea la clave nueva con otras dos memorias
   y desde otra cuenta de usuario del ordenador: `clave.sh` se niega si en la tuya sigue la antigua.
3. Si la antigua no la tiene nadie más, publica una última versión firmada con ella cuyo `liminal-keyring` traiga las dos claves
   (`cat antigua.gpg nueva.gpg > liminal.gpg`, y las dos huellas en `liminal-trusted`). En la siguiente, ya firmada con la nueva, la huella antigua pasa
   a `liminal-revoked`.
4. Si la tiene alguien, los equipos no pueden fiarse de nada que firme: cada persona tendrá que instalar a mano el `liminal-keyring` nuevo. Avisa en
   la web y en GitHub, con la huella nueva.

`revocacion.rev` sirve para anular la clave entera cuando ya no se puede abrir. gpg no lo acepta tal cual: hay que quitar los dos puntos que lleva
delante de `-----BEGIN`.

## Ensayarlo

En una máquina virtual con Arch o Liminal OS que se pueda tirar, con `base-devel`:

```bash
sudo packages/ensayo-firma.sh --maquina-de-pruebas
```

Hace con claves de usar y tirar todo lo de esta página, con dos memorias USB simuladas y el pacman del sistema: crear, firmar, un byte cambiado,
la imagen, un robo, un ordenador nuevo y la caducidad, adelantando el reloj. Repítelo si cambias `clave.sh`, `build.sh` o `liminal-keyring`.
