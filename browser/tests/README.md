# Pruebas públicas

`externas/` no está en el repositorio: cada colección se descarga aparte.

## test262 (motor de JavaScript)

Revisión usada: `3bdf15a6e251c469fea90cc613486b84272785a7` (2026-12-20).

```sh
git init tests/externas/test262
git -C tests/externas/test262 fetch --depth 1 https://github.com/tc39/test262 3bdf15a6e251c469fea90cc613486b84272785a7
git -C tests/externas/test262 checkout FETCH_HEAD
cargo run --release -p lb-js --example test262 -- --list tests/test262-fallos.txt
```

Sin carpetas corre todo salvo `intl402`, que se pide aparte. Cada prueba sin marca de modo se ejecuta dos
veces, en modo normal y en estricto, y solo cuenta si pasan las dos. Lo que el motor no implementa cuenta como
fallo. Tope de cada ejecución: 10 segundos y 512 MB.

`test262-fallos.txt` es la lista de fallos conocidos: el corredor termina con error si falla algo que no está
en ella. Se rehace con `--write tests/test262-fallos.txt`.
