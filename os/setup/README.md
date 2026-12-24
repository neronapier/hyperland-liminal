# liminal-setup

Instalador de Liminal OS: un motor en Rust (este paquete) y una ventana en QML que solo pregunta.
La ventana habla con el motor así, siempre como root (`sudo -n liminal-setup …`):

| Orden | Entrada | Salida |
|---|---|---|
| `data [idioma]` | – | un objeto JSON con todo lo que se puede elegir |
| `plan` | respuestas | `{before:[…], after:[…], steps:["…"], warnings:["…"]}`; no cambia nada |
| `run` | respuestas | una línea JSON por suceso |
| `cancel [idioma]` | – | pide parar a un `run` en marcha, también al de `repair`; deja los discos desmontados |
| `repair find [idioma]` | – | `{systems:[…]}`: los sistemas instalados y los discos cifrados donde puede haber uno |
| `repair look` | petición | qué le pasa a uno y qué se haría; monta todo en solo lectura |
| `repair run` | petición | lo repara, con los mismos sucesos que `run` |

`id` cambia si otro disco toma ese nombre o si cambian sus particiones: hay que devolverlo tal cual. Un disco sin tabla de particiones pero
con algo dentro trae una parte cuyo `path` es el del propio disco; solo está vacío si es un hueco.

Un error es `{"error":"texto para mostrar"}` y código 1. El motor vuelve a comprobarlo todo: no se fía de la ventana.

`plan` sin `user` ni `password` (ausentes o vacíos) comprueba solo la parte del disco: `disk`, `serial`, `id`, `size`, `mode`, `part`,
`part_size`, `manual`, `fs`, `bootloader` y `encrypt`. `run` lo exige todo.

`before` y `after` tienen la forma de `parts` de `data` (`path`, `start`, `size`, `fs`, `label`, `os`; los huecos, con `fs` «free»).
En `after`, además, `mount` («/», «/boot»… o vacío), `new` (cierto si se crea o se formatea) y `encrypt`.

**Idioma.** Los textos para el usuario salen en el idioma pedido: `error`, `steps`, `warnings`, `blocked`, `why`, los `text` de `run`
y el `name` y `about` de `packages`. Lo dice el campo `lang` de las respuestas (un código como `"es"`, `"en"` o `"pt_BR"`; si falta, `"es"`) y, en `data` y `cancel`,
un argumento opcional: `liminal-setup data en`. Un idioma desconocido se trata como `en`. El registro va siempre en español.

Español e inglés van en el código, en pares. De los otros doce, `src/texts/<idioma>.txt` tiene lo que más se ve (los pasos, lo que se
va a borrar, los avisos y los programas), en líneas `inglés = traducción` con `%1` para lo que cambia; lo que no está ahí, casi todo
errores raros, sale en inglés. Al cambiar uno de esos textos ingleses hay que cambiar su línea en los doce: una prueba lo comprueba.

## Respuestas
```jsonc
{
  "disk": "/dev/vda", "serial": "…", "id": "…", "size": 0,        // tal como los dio «data»: si han cambiado, no se toca nada
  "mode": "erase",       // erase | free | replace | shrink | manual
  "part": "/dev/vda3",   // replace: la que se sustituye; shrink: la que se encoge (con batería o si el disco avisa de que falla, se niega)
  "part_size": 0,        // shrink: tamaño con el que se queda, en bytes
  "manual": [            // manual: en orden
    {"op":"table"},                                                    // tabla GPT nueva: borra el disco
    {"op":"delete","part":"/dev/vda4"},
    {"op":"create","start":0,"size":0,"fs":"btrfs","mount":"/","label":"","encrypt":false},  // bytes
    {"op":"use","part":"/dev/vda1","format":false,"fs":"fat32","mount":"/boot","label":""}   // edita o monta una que existe
    // Hace falta una raíz («/», al menos 18 GiB, formateada) y una fat32 en «/boot» de 300 MiB o más. Con GRUB también vale una
    // fat32 en «/efi» o «/boot/efi» si el núcleo queda en ext4 o btrfs sin cifrar. La memoria de intercambio: fs y mount «swap».
  ],
  "fs": "btrfs",         // btrfs | ext4 | xfs | f2fs, para la raíz
  "bootloader": "limine",// limine | systemd-boot | grub
  "secure": false,       // claves propias de Secure Boot: solo si «data» dice canSign
  "encrypt": "",         // contraseña del disco; vacía = sin cifrar
  "locale": "es_PE.UTF-8", "formats": "es_PE.UTF-8",
  "model": "pc105", "layout": "latam", "variant": "",
  "zone": "America/Lima",
  "hostname": "…", "name": "…", "user": "…", "password": "…",
  "root_password": "",   // vacía = cuenta root cerrada
  "autologin": false,
  "nvidia": false, "games": false,   // descargan paquetes: necesitan red
  "packages": [],        // claves de los grupos de «data»
  "lang": "es"           // idioma de los textos para el usuario
}
```

## Datos (`data`)
`uefi`, `secureBoot` (`none`, `off`, `setup`: la placa espera claves nuevas, u `on`: `plan` lo avisa el primero), `canSign` (se puede pedir `secure`: placa en `setup` y `sbctl` en la imagen), `online`, `ram`, `min` (bytes), `disks` [{`path`,`id`,`model`,`serial`,`size`,`removable`,`table`,`blocked`,
`parts`:[{`path`,`start`,`size`,`fs`,`label`,`os`,`min_size` (0 = no se puede encoger, y `why` dice por qué)}] con los huecos como `{"path":"","fs":"free",…}`}],
`locales` [{`key`,`name`}], `zones` [{`key`,`lat`,`lon`,`country`}] (`country`: código de dos letras de `zone.tab`), `models`, `layouts` [{`key`,`name`,`variants`:[{`key`,`name`}]}],
`bootloaders` y `filesystems` (listas de claves, `["limine","systemd-boot","grub"]`, solo con lo posible en ese equipo; los nombres y las
descripciones los pone la ventana), `gpus` [{`name`,`driver`: `nvidia`|`nvidia-580`|`nvidia-legacy`|`amd`|`intel`|`other`,`offer`: esta imagen puede
instalar su controlador de NVIDIA; el 580, de las GTX 750, 900 y 1000, solo está en `[liminal]`}], `packages` [{`key`,`name`,`about`,`download`,`size` (instalado),`default`}],
`sizes` {`nvidia`,`nvidia-580`,`games`,`letters`: {`download`,`size`}} (medidos a mano y aproximados; sin contar las actualizaciones que haya),
`taken` (nombres que no puede tener el usuario nuevo: los de los usuarios y grupos del sistema).

## Sucesos de `run`
`{"step":1,"of":6,"text":"…"}` · `{"percent":37}` (del total) · `{"log":"…"}` · `{"done":true,"signed":false,"warnings":["…"]}` (`signed`: la placa ha guardado las claves del equipo; `warnings`: lo que no ha salido bien
sin impedir la instalación, como los programas que no se han podido descargar) · `{"error":"…","log":"/var/log/liminal-setup.log"}`

Si se ha cifrado, justo antes de `done` llega `{"recovery":"…"}`: la clave de recuperación, en grupos separados por guiones. Solo sale por
ahí, nunca en `log` ni en el registro, y no se puede volver a pedir. La ventana la enseña una vez y la olvida. Si no se ha podido crear, no llega
y lo dice un aviso de `warnings`.

## Reparar (`repair`)
Vuelve a dejar en condiciones de arrancar un sistema ya instalado. Nunca formatea, no toca las particiones ni monta `/home`.

Petición de `look` y de `run`: `{"lang":"es","root":"/dev/vda2","id":"…","password":"","copy":""}`. `root` e `id` son los de `find`; si el
disco ha cambiado, se niega. `password` es la contraseña del disco o su clave de recuperación, con guiones o sin ellos. `copy`, solo en `run`,
es la copia a la que volver.

- `systems`: [{`root`,`id`,`size`,`disk`,`model`,`removable`,`locked` (cifrado: no se sabe qué hay dentro),`name`,`computer`,`last` (segundos desde
  1970; 0 = no se sabe),`busy` (abierto en otro programa),`broken` (no se puede leer),`unfinished` (la instalación no terminó)}]
- `look`: `computer`, `loader`, `signed` (usa Secure Boot), `problems` [{`key`,`level`: `fault` (impide arrancar) | `note` | `danger` (hay que
  confirmarlo),`text`}], `steps` (qué se hará), `copies` [{`id`,`time`,`reason`,`packages`}], `suggested` (copia aconsejable o vacío) y
  `possible` (falso si no hay partición de arranque donde escribir).

`run` rehace siempre todo, aunque `look` no haya visto nada: `fstab` si falta o nombra discos que no están (guarda antes `fstab.antes-de-reparar`), los
archivos perdidos de los programas principales (de la caché de pacman o de internet), el núcleo, la imagen de inicio con los controladores de
este equipo, el gestor, su menú si no lleva a este sistema, las firmas y la entrada de la placa. Al final vuelve a mirarlo y falla si queda
algo mal. Cada archivo se escribe aparte y sustituye entero al anterior: si se corta, basta con repetirlo. Si en `/boot` no cabe todo,
quita los núcleos de las copias más antiguas, que siguen sirviendo. Un sistema hibernado pierde lo que tenía abierto, y `look` lo avisa.

## Teclas (`keys <distribución> [variante]`)
Lo que escribe cada tecla, para dibujar el teclado: `{"AE01":["1","!","|","¡"],…}` (sola, con Mayús, con AltGr y con las dos).
Los nombres son los de xkb: `TLDE`, `AE01`–`AE12`, `AD01`–`AD12`, `AC01`–`AC11`, `BKSL`, `LSGT` y `AB01`–`AB10`. No necesita root.

## Menús de arranque
El motor escribe las entradas; el aspecto sale de la imagen del sistema, si está:

| Gestor | Aspecto | Dónde queda |
|---|---|---|
| Limine | `/usr/share/liminal-os/limine/limine.conf`: solo opciones globales (colores, letra, `wallpaper: boot():/liminal/…`). El resto de los archivos de esa carpeta se copian a `/boot/liminal/` | `/boot/limine.conf`; en una partición EFI compartida, `/boot/EFI/liminal/limine.conf` |
| GRUB | `/usr/share/grub/themes/liminal/`: `theme.txt`, imágenes y letras. Se copia entero a `/boot/grub/themes/liminal/`, porque GRUB no puede leer una raíz cifrada | `/etc/default/grub` y `/boot/grub/grub.cfg` |
| systemd-boot | no admite temas | `/boot/loader/` |

`timeout`, `default_entry`, `editor_enabled`, `terse` y las entradas son del motor. Si la imagen trae Plymouth, se añade a la imagen de
arranque (`/etc/mkinitcpio.conf.d/liminal.conf`) y se arranca con `splash`.

Los menús nombran siempre `vmlinuz-linux` e `initramfs-linux.img`, que pacman sustituye al actualizar el núcleo. Unos «hooks» en
`/etc/pacman.d/hooks` ponen al día el propio gestor; con GRUB, otro quita de `/etc/grub.d/10_linux` la palabra «Linux» que añade al nombre. Windows se arranca desde su propia partición EFI, en la que solo se
escribe si en el modo manual se elige como partición de arranque; aun entonces, sin tocar sus archivos.

### Si se corta a medias

La partición de arranque nueva es lo primero que se formatea, y nace con Limine y un menú que solo dice que la instalación no terminó y qué
hacer. Vale para los tres gestores. El gestor elegido se prepara aparte y sustituye a ese menú al final del todo (`Loader::finish`), con el
sistema y los programas adicionales ya escritos en el disco: hasta entonces, un corte deja un disco que lo explica, nunca uno que parece bien y no
arranca. En una partición compartida no se pone el aviso: nuestro gestor no entra en el menú del firmware hasta el final, y los demás
sistemas arrancan como siempre.

Al volver a instalar, `/etc/liminal-setup.pendiente` hace que la raíz a medias salga como «Liminal OS (sin terminar)»; al reemplazarla se reutiliza
la partición de arranque que se creó justo delante. `EFI/liminal/pendiente`, en una compartida, dice que los archivos con nuestros nombres son
de ese intento y no de otro Linux.

### Arranque seguro (`signing.rs`)

Con `secure`, y ya con el sistema completo y arrancable, `liminal root-secure prepare` crea las claves y firma dentro del sistema nuevo, y
`liminal root-secure enroll` las guarda en la placa, lo último. Un corte o un fallo dejan un equipo que arranca con Secure Boot desactivado, y un
aviso en `warnings`. Las claves nunca pasan por el USB ni por el registro. Quien repare un sistema montado llama a `signing::again`: no hace
nada si ese sistema no firma su arranque.

### Probar el reinicio en QEMU

Con `bootindex=0` en el USB, el firmware (OVMF) rehace el orden en cada arranque y borra la entrada «Liminal OS», así que
«Reiniciar» vuelve a la ISO. No es un fallo del motor: sin `bootindex`, la entrada se conserva la primera y arranca el disco
aunque el USB siga puesto.
