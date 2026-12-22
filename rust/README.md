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

## Comprobar

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Lo mismo se ejecuta en GitHub con cada cambio. Una de las pruebas recorre `dots/` y falla si la interfaz o un atajo llama a una orden u opción que no existe.
`LIMINAL_SHARE` cambia la carpeta `/usr/share/hyperland-liminal`, y `LIMINAL_GEMINI_URL`, el servidor de Gemini, para hacer pruebas.
