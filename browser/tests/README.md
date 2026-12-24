# Pruebas públicas

No se guardan en el repositorio: se descargan en `browser/tests/externas/`, que git ignora. Si no están, las pruebas que las usan lo dicen y se saltan; las propias (`crates/*/tests/casos` y las de cada módulo) funcionan siempre.

## HTML: html5lib-tests y web-platform-tests

| Repositorio | Revisión | Qué se usa |
|:--|:--|:--|
| `html5lib/html5lib-tests` | `c5495c539ca8a79c3c5107f5f14010bcff9a35d5` | `tokenizer/`, `encoding/` |
| `web-platform-tests/wpt` | `c8ec912ca5816233b6c5c548ce5090d91518f02c` | `html/syntax/parsing/resources/*.dat` |

Las de construcción del árbol se mudaron de html5lib-tests a web-platform-tests en junio de 2026; son las mismas, puestas al día.

```bash
mkdir -p browser/tests/externas && cd browser/tests/externas
git clone https://github.com/html5lib/html5lib-tests
git -C html5lib-tests checkout c5495c539ca8a79c3c5107f5f14010bcff9a35d5
git clone --filter=blob:none --no-checkout https://github.com/web-platform-tests/wpt
git -C wpt sparse-checkout set html/syntax/parsing
git -C wpt checkout c8ec912ca5816233b6c5c548ce5090d91518f02c
curl -o html-spec.html https://html.spec.whatwg.org/   # Para medir la velocidad

cd ../..
cargo test -p lb-html -- --nocapture   # Escribe cada porcentaje y cada fallo
cargo run --release -p lb-html --example velocidad -- tests/externas/html-spec.html
```

Resultado del 23 de diciembre de 2026:

| Prueba | Pasan | Fuera, y por qué |
|:--|:--|:--|
| Tokenizador: lo que sale | 7042 de 7042 (100 %) | 4 con medio par de UTF-16, que un texto de Rust no puede tener; 4 de `xmlViolation`, que son para convertir a XML |
| Tokenizador: errores, con línea y columna | 7026 de 7042 (99,77 %) | – |
| Árbol | 1967 de 1967 (100 %) | 6 de `scripted_*`, que necesitan JavaScript; no se comparan los `#errors` del árbol, que no se anotan |
| Codificación | 82 de 82 (100 %) | 1 de `scripted/`, que necesita JavaScript |

Los 16 errores que no coinciden son de `test3.test`, de `<?a a` a `<?Z Z?`: piden que el final del texto esté en la columna 4, donde no está. En el resto del archivo, el final se cuenta donde acaba el texto, y así se hace aquí.

Cada caso se analiza entero y byte a byte, con scripts y sin ellos si no dice otra cosa.
