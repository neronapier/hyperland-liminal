# `liminal` por dentro

Un solo programa con todas las herramientas del escritorio. `liminal --help` muestra las órdenes y `liminal <orden> --help`, las opciones de cada una. Esa ayuda sale del código, así que siempre está al día.

```text
src/
  main.rs        arranque
  cli.rs         tabla de órdenes: argumentos, ayuda, errores
  commands/      un módulo por tema, cada uno con su lista COMMANDS
    install/     install, update, uninstall y doctor
  graphics/      color e imagen, sin saber nada del escritorio
  util/          rutas, procesos, red, ajustes y preguntas a Hyprland
assets/          plantillas que se incluyen en el programa
```

## Añadir una orden

1. En el módulo que corresponda de `src/commands/`, añade una entrada a `COMMANDS`:

   ```rust
   Command {
       name: "lock greeting",
       args: "<nombre>",
       about: "Saludo para la pantalla de bloqueo",
       options: &[flag(&["-s", "--short"], "sin la hora")],
       needs: &["hyprlock"],
       run: |a| greeting(&a.rest[0], a.flag("--short")),
       ..Command::BASE
   },
   ```

2. Escribe la función. Devuelve `Res<i32>`: el código de salida, o un mensaje de error.
3. Si es un módulo nuevo, inclúyelo en las dos listas de `src/commands/mod.rs`.

De la entrada salen la ayuda, el rechazo de opciones y argumentos que no existen, y los programas que comprueba `liminal doctor` (`needs`). Con `notify: true`, si la orden se lanza desde un atajo o un botón, el error se muestra como notificación.

## Normas

- **Códigos de salida:** 0 si va bien, 1 si falla y 2 si la orden está mal escrita. `keyring lookup` usa además el 1 para «no hay claves» y el 2 para «no se pueden leer»: la interfaz depende de ello.
- **Otros programas:** `output` y `quiet` tienen un límite de 15 segundos; para tareas más largas, `run_for` y `quiet_for`. Solo `chosen` espera sin límite, porque es para lo que elige el usuario (`slurp`, `kdialog`). Se ejecutan sin pasar por una shell.
- **Archivos:** se escriben con `write`, que nunca deja uno a medias. Los cambios que pueden coincidir se hacen por turnos, con `lock`.
- **Archivos instalados:** no se modifican al usar el escritorio. `liminal update` los tomaría por cambios del usuario y dejaría de actualizarlos.
- **Secretos:** por variable de entorno o por la entrada estándar, nunca como argumento.
- **Idioma:** la ayuda y los errores, en español; los comentarios del código, en inglés. `i18n` y las notificaciones heredadas conservan el inglés del original.

## Programas (`liminal apps …`)

Instala, quita y actualiza con pacman, y hace antes una copia del sistema para poder volver atrás. Se llama al programa `pacman` y no
a su biblioteca: si una actualización trae una libalpm nueva, `liminal` sigue arrancando y puede deshacerla.

| Orden | Qué hace |
|---|---|
| `apps install [--update] [--multilib] [--no-copy] <paquete…>` | instala |
| `apps remove <paquete…>` | quita, con lo que solo usaban ellos |
| `apps update` · `apps repair` | actualiza todo · termina lo que se cortó a medias |
| `apps restore <copia>` · `apps forget <copia>` | vuelve a una copia · la borra |
| `apps install --flathub <id>` · `apps remove --flathub <id>` | lo mismo con un programa de Flathub, sin pedir permiso |
| `apps flathub` | descarga la lista de Flathub; desde entonces `search` y `explore` la incluyen |
| `apps access <id>` | permisos amplios y tamaño de un programa de Flathub |
| `apps watch` | repite los sucesos de la operación en marcha desde el principio y la sigue |
| `apps cancel` · `apps answer <pregunta> <opción>` | cancela (solo hasta que acaba la descarga) · responde |
| `apps open [página]` · `apps notice` | abre la ventana · avisa al iniciar la sesión de un corte, de una copia en uso o de actualizaciones |
| `apps explore`, `search`, `show`, `installed`, `updates`, `plan`, `status` | consultas, sin permisos; un objeto JSON |

Las que cambian algo se lanzan **como el usuario**: piden permiso con polkit (`pkexec`, acciones `os.liminal.*`, a través de `liminal-admin`) y no necesitan
terminal. Esperan hasta el final y escriben un objeto JSON por línea. Un programa que ya es root usa
`/usr/lib/liminal/liminal-admin install-packages [--update] [--multilib] [--no-copy] -- <paquete…>`, que empieza la operación y vuelve
enseguida (código 3 si ya hay otra), y la sigue con `liminal apps watch`. Solo se admiten nombres de paquete, nunca opciones de pacman.

El trabajo lo hace el servicio `liminal-apps`, que no se corta al cerrar la ventana ni la sesión. Solo hay uno a la vez.
Mientras dura, impide apagar y suspender. Solo quien lo empezó puede seguirlo, responder o cancelarlo; `apps status` dice si es suyo (`mine`),
si la interfaz de su carpeta no es la del sistema (`session`) y, tras un corte, qué quedó a medias (`pending`).

**Sucesos:**

```jsonc
{"job":"install","packages":["vlc"],"update":false}       // siempre el primero
{"names":{"firefox":"Firefox"}}                            // cómo se llaman esos paquetes, si son programas
{"stage":"download","cancellable":true}                   // waiting (con "who") | resolve | download | copy | install | remove | restore | finish
{"plan":{"download":0,"size":0,"packages":[],"removed":[]}}  // bytes; lo que se va a instalar y a quitar
{"percent":37.5,"done":0,"total":0}                       // del total; al instalar, con "package", "n" y "of"
{"replaced":{"old":"a","new":"extra/b"}}                  // la distribución ha sustituido un paquete por otro
{"question":{"id":1,"kind":"conflict","new":"…","old":"…","default":1}}          // 0 = quitar «old», 1 = no
{"question":{"id":2,"kind":"provider","of":"…","options":["…"],"default":0}}     // el número de la opción
{"question":{"id":3,"kind":"key","key":"…","default":1}}                         // 0 = confiar, 1 = no
{"answered":1}
{"log":"…"}                                               // avisos de pacman, en inglés
{"done":true,"copy":"20261222-203231","pacnew":[],"reboot":["kernel"],"session":false,"hooks":false,"ours":""}  // código de salida 0; "nothing": no había nada que hacer
{"error":"…","code":"network","copy":""}                  // código de salida 1; 126 si no se dio permiso
```

`session`: ha cambiado Umbra y basta con cerrar la sesión. `ours`, también en `apps updates`: `away` si el repositorio propio no responde y
`refused` si su firma no es válida; en los dos casos lo demás sigue. `reboot`: `kernel`, `driver`, `system` o `restore`. `code`: `running` (hay otra operación), `dismissed` (el usuario cerró la petición de
contraseña), `denied`, `cancelled`, `stale` (hay que repetir con `--update`), `network`, `space` (el texto son los bytes necesarios y los
libres), `boot-space`, `conflict`, `dependencies`, `files`, `missing`, `signature`, `vital` (no se puede quitar), `copy` (no se ha podido
hacer la copia; no se ha cambiado nada), `elsewhere` (se ha arrancado una copia, o hay que reiniciar tras volver a una), `boot`,
`interrupted` (quedó a medias: `apps repair`, o `apps restore` con `copy`), `busy`, `pacman`, `other`.

**Flathub.** `repo` es `flathub` y `package` su identificador. El trabajo lo hace el servicio de usuario `liminal-flathub`, con los mismos
sucesos: el primero lleva `"flathub":true`, la etapa es `flathub` y, si falla, el código puede ser `flatpak`. `apps update` actualiza primero
el sistema y después estos; el final es el del sistema con `"system":true` y, si solo fallan
ellos, `"flathub":"<código>"`. Un programa que está en los dos sitios sale
una vez, el de Arch salvo que el instalado sea el otro, y `apps show` da el otro en `other`. Se reconocen por el identificador, o por el
mismo nombre con la misma página web.

**Nunca hay actualizaciones parciales.** Los repositorios se consultan en una base de datos aparte, donde se resuelve y se descarga
todo; la del sistema solo cambia justo antes de instalar. Por eso un sistema antiguo puede contestar `stale`: lo que conoce ya no está en
los servidores. `apps plan install <paquete>` lo dice antes (`"update":true`).

**Copias.** Con la raíz en btrfs y el subvolumen `@`, cada operación guarda antes `/@liminal/<fecha>/root`, y en `/boot/liminal/copias/`
su núcleo, si `/boot` es otra partición. Salen en el menú de Limine, GRUB y systemd-boot. Volver a una cambia `@` de un golpe, y lo que
había pasa a ser otra copia. Se guardan tres de actualizaciones y tres de lo demás, hasta el 10 % del disco (de 4 a 20 GiB). `/home`,
`/var/log` y los paquetes descargados son otros subvolúmenes y no cambian. Con otros sistemas de archivos no hay copias (`apps status`).

**Núcleo anterior** (`root-kernel`, solo con el paquete `liminal-os`). `06-liminal-nucleo.hook` llama a `begin` antes de que mkinitcpio y
DKMS borren nada: copia el núcleo y su imagen en `/boot/liminal/anterior`, enlaza sus módulos en `/usr/lib/liminal/anterior`, apunta en
`pending.json` lo que cambia (para `apps repair`) y lo deja como entrada predeterminada. `99-liminal-nucleo.hook` llama a `end`, que
devuelve el menú al nuevo solo si su núcleo y su imagen están completos. Al arrancar el anterior, `liminal-kernel-modules.service` repone
sus módulos y, si el resto del controlador de NVIDIA ya es de otra versión, no lo carga: la pantalla funciona sin aceleración o con la otra
tarjeta. `liminal-kernel.timer` lo borra cuando alguien ha llegado a su escritorio con el nuevo. Si en Btrfs ya hay una copia que arranca
sola, no hace falta y no se hace. Si el cambio se hizo desde la ventana, `end` devuelve a
`/usr/lib/modules` los módulos del núcleo en marcha, con una marca `.liminal`, para que hasta reiniciar funcione lo que se conecte; se
quitan en el arranque siguiente. Para volver a instalar a mano ese mismo núcleo mientras está en uso, o antes de reiniciar:
`pacman -U --overwrite '/usr/lib/modules/*' <paquete>`.

## Firmware (`liminal system firmware …`)

| Orden | Qué hace |
|---|---|
| `system firmware [--refresh] [--force]` | aparatos, versión nueva, qué cambia y por qué no se puede ahora (`problem`); con `--refresh`, descarga antes la lista |
| `… install <aparato> <versión>` | empieza y vuelve enseguida; el trabajo lo hace `… work` |
| `… watch` · `… cancel` · `… dismiss` | sigue el trabajo · cancela, solo mientras descarga · olvida cómo acabó |
| `… activate <aparato>` | estrena una versión que espera a que se le diga |
| `… reports <on\|off>` | enviar a LVFS cómo va cada actualización; apagado de fábrica |
| `… notice [--result]` | avisa de cómo acabó la que esperaba al reinicio y, una vez por versión, de lo nuevo |

`state` de un aparato: `update`, `current`, `restart`, `shutdown` o `activate`. `watch` escribe el trabajo entero en cada línea: `state` (`running`, `done`,
`failed`, `cancelled`), `step` (`prepare`, `download`, `install`), `progress` de 0 a 1, `request` (lo que tiene que hacer el usuario) y, si falla, `error`:
una palabra que la página traduce, con el texto original en `detail`. fwupd no contesta mientras escribe: por eso quien pregunta entonces recibe lo último
que se supo, con `"busy":true`.

Para probar sin aparatos reales, en una máquina virtual: `TestDevices=true` en `/etc/fwupd/fwupd.conf` añade una cámara falsa. Nunca en un equipo de verdad.

## Comprobar

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Lo mismo se ejecuta en GitHub con cada cambio. Una de las pruebas recorre `dots/` y falla si la interfaz o un atajo llama a una orden u opción que no existe.

La interfaz tiene las suyas en `pruebas/`:

```bash
cargo run -- textos       # textos sin traducir
cargo run -- analisis     # qmllint, contra base/qmllint.txt
cargo run -- ventanas     # abre todo en claro, oscuro, español e inglés; mira también lo que oiría un lector de pantalla
cargo run -- idiomas      # textos cortados o encimados en hebreo y alemán en una pantalla pequeña, contra base/idiomas.txt
cargo run -- imagenes     # compara unas pantallas con imagenes/
cargo run -- uso 240      # cuatro horas de uso, con la memoria anotada cada tres minutos
```

Las cuatro últimas cambian ajustes y abren programas: solo funcionan en un contenedor o una máquina virtual de Arch, con los paquetes que instala el trabajo `interfaz` de `.github/workflows/ci.yml`. Si un aviso o una captura cambia a propósito, `--aceptar` guarda lo nuevo. Con poca memoria, `UMBRA_A_LA_VEZ=1`; en un equipo lento, `UMBRA_ESPERA=2`. `idiomas ii-claro-es_MX-1600x900`, con las combinaciones que hagan falta, deja en `salida/` una captura de cada ventana y panel: sirve para comparar antes y después de un cambio.

En hebreo la interfaz se refleja. Cada ventana o panel nuevo lleva `LayoutMirror {}` una vez, y Qt da la vuelta a filas, listas y anclas; lo colocado a mano con `x` y los iconos que señalan un lado son cosa de `Mirror.qml`; el borde de la pantalla al que se pega un panel, de `Translation.rightToLeft`. Lo que no cambia de sentido, como el código o una combinación de teclas, lleva `LayoutMirroring.enabled: false`. `cargo test` avisa de la ventana que se quede sin ello.

`liminal system check` comprueba el equipo y guarda lo que encuentra en `~/.local/state/liminal/check.json`, para seguir tras suspender o reiniciar. `LIMINAL_CHECK_FACTS=archivo.json` sustituye lo que ve por lo que diga ese archivo, con las claves de `facts` (`graphics`, `wifi`, `sound`…) y además `live`, `virtual`, `errors` y `after`: así se prueban fallos y equipos que no se tienen.

`LIMINAL_SHARE` cambia la carpeta `/usr/share/hyperland-liminal`, y `LIMINAL_GEMINI_URL`, el servidor de Gemini, para hacer pruebas.
