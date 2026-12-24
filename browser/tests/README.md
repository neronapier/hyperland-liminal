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

## CSS: web-platform-tests

Aquí no hay JavaScript que ejecute las pruebas, así que se leen sus tablas de casos (`test_valid_value("color", "red")` y parecidas) y se comprueba cada uno en Rust. La revisión es otra que la de HTML; por eso va en su propia carpeta. `LIMINAL_WPT` dice otra, y `LIMINAL_WPT_FAILS`, dónde escribir la lista de fallos.

```bash
cd browser/tests/externas
git clone --filter=blob:none --no-checkout https://github.com/web-platform-tests/wpt wpt-css
git -C wpt-css sparse-checkout set css/{css-align,css-animations,css-backgrounds,css-box,css-cascade,css-color,css-conditional,css-content,css-display,css-easing,css-flexbox,css-fonts,css-grid,css-images,css-lists,css-logical,css-masking,css-nesting,css-overflow,css-position,css-properties-values-api,css-pseudo,css-sizing,css-syntax,css-text,css-transforms,css-transitions,css-ui,css-values,css-variables,cssom,filter-effects,mediaqueries,selectors,support}
git -C wpt-css checkout b9c850702a053dab89273929bccb65037bc7d3ba

cd ../..
cargo test --release -p lb-css --test wpt -- --nocapture   # Escribe el porcentaje de cada zona
cargo run --release -p lb-css --example rapidez            # 10 000 elementos y 5000 reglas
cargo run --release -p lb-css --example rapidez -- pagina.html   # Una página guardada, con sus hojas al lado
LIMINAL_SEEDS=4000 cargo test --release -p lb-css --test pages little   # Actualizar por partes da lo mismo que de cero
```

Resultado del 24 de diciembre de 2026: **11933 de 14605 (81,70 %)**. `css-align` 83,93 %, `css-animations` 52,54 %, `css-backgrounds` 90,51 %, `css-box` 91,09 %, `css-cascade` 97,12 %, `css-color` 95,24 %, `css-conditional` 95,86 %, `css-content` 86,21 %, `css-display` 70,11 %, `css-easing` 71,79 %, `css-flexbox` 85,11 %, `css-fonts` 69,74 %, `css-grid` 74,69 %, `css-images` 84,71 %, `css-lists` 88,93 %, `css-logical` 93,89 %, `css-masking` 84,62 %, `css-overflow` 76,42 %, `css-position` 87,50 %, `css-properties-values-api` 78,79 %, `css-pseudo` 87,80 %, `css-sizing` 69,97 %, `css-syntax` 100,00 %, `css-text` 66,84 %, `css-transforms` 93,20 %, `css-transitions` 93,85 %, `css-ui` 84,92 %, `css-values` 70,97 %, `css-variables` 100,00 %, `filter-effects` 84,24 %, `selectors` 82,90 %.

Fuera quedan 389 llamadas: las que calculan sus valores con JavaScript al momento y las 72 de tres páginas de `css-values` que definen su propia `test_computed_value`, con otros argumentos. También quedan fuera los casos escritos con código suelto (`test(() => …)`); los que se comparan por imagen; y los de `@keyframes` y `@counter-style` por capas, que se ven en lo pintado y tienen aquí su propia prueba. Lo que no se admite todavía cuenta como fallo: buena parte de los que faltan son de propuestas recientes (`random()`, `calc-size()`, `animation-range`, `grid-lanes`, `text-autospace`…).

## Composición y dibujo: reftests de web-platform-tests

Cada prueba son dos páginas que, dibujadas por este motor, tienen que quedar iguales punto por punto (con el margen que declare la propia prueba). Revisión `b9c850702a053dab89273929bccb65037bc7d3ba`, con las carpetas `css/…` que se quieran probar, `css/support`, `css/reference`, `fonts`, `images`, `support` y `svg`.

```bash
cd browser
cargo run --release -p lb-layout --example reftests -- tests/externas/wpt --fallos carpeta css/css-flexbox css/CSS2/floats
cargo test -p lb-layout --test reftests   # Las propias, en crates/layout/tests/pages: van siempre
```

Resultado del 24 de diciembre de 2026: **11477 de 15023 (76,4 %)**; CSS2, 5433 de 5942. `css-flexbox` 92,3 %, `CSS2` 91,4 %, `css-lists` 88,5 %, `css-transforms` 86,9 %, `css-backgrounds` 84,5 %, `css-grid` 84,4 %, `css-position` 80,8 %, `css-sizing` 78,1 %, `css-align` 69,7 %, `css-tables` 69,0 %, `svg` 66,4 %, `css-ui` 65,8 %, `css-text` 64,4 %, `css-pseudo` 64,0 %, `css-masking` 63,9 %, `css-images` 62,9 %, `css-display` 61,8 %, `css-text-decor` 61,4 %, `compositing` 59,6 %, `css-multicol` 58,6 %, `css-content` 55,2 %, `css-overflow` 51,5 %, `filter-effects` 45,2 %, `css-borders` 35,1 %, `css-inline` 20,8 %, `css-box` 5,1 %, `css-gaps` 4,3 %.

Con `LETRA_FIJA=carpeta:Familia` el corredor usa esa familia como `monospace`. Varias pruebas la necesitan de ancho fijo de verdad: con JetBrains Mono, `css-text` da 68,1 % y `css-overflow` 54,1 %, y `css-text-decor` baja a 44,4 % porque su letra cambia dónde quedan las marcas de énfasis.

`--cambios` comprueba que recomponer solo lo que cambia da lo mismo que componer la página entera: 4507 de 4507 en las diez carpetas de composición.

Fuera, sin contar: 2999 con JavaScript, 1045 grid-lanes, 619 escritura vertical, 58 impresión, 32 flex-wrap: balance, 32 sin referencia o ilegible, 1 MathML. Lo que no se admite todavía cuenta como fallo, y en algunas carpetas es casi todo: `line-clamp` nuevo en `css-overflow`, `margin-trim` en `css-box`, `text-box-trim` e `initial-letter` en `css-inline`, líneas entre huecos en `css-gaps`.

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

Resultado del 2026-12-24, sin caídas ni pruebas que pasen del tiempo:

| Carpeta | Pasan | Total | % |
|---|---|---|---|
| `annexB` | 1071 | 1074 | 99,72 |
| `built-ins` | 23687 | 24008 | 98,66 |
| `harness` | 119 | 119 | 100,00 |
| `language` | 23814 | 23987 | 99,28 |
| `staging` | 1467 | 1487 | 98,66 |
| **Todo lo anterior** | **50158** | **50675** | **98,98** |
| `intl402`, aparte | 1900 | 3436 | 55,30 |

`Temporal` pasa entero en `built-ins`; de los calendarios solo tiene los que siguen los meses del gregoriano (ISO,
gregoriano, japonés, budista y de la República de China), y los demás son casi todo lo que falla en `intl402`.
No están: `Atomics.waitAsync` y los agentes de prueba, `ShadowRealm`, las letras nuevas de Unicode 17, `import defer`,
los módulos de fuente y de bytes, los decoradores y las llamadas de cola. `Intl` solo sabe inglés y español, con
calendario gregoriano, y no tiene `DisplayNames` ni `DurationFormat`.

## URL: web-platform-tests

```sh
mkdir -p tests/externas/url && cd tests/externas/url
for f in urltestdata setters_tests toascii percent-encoding; do
  curl -LO https://raw.githubusercontent.com/web-platform-tests/wpt/master/url/resources/$f.json
done
cd ../../.. && cargo test -p lb-net --test wpt_url -- --nocapture
```

Resultado del 23 de diciembre de 2026: 987 de 987 direcciones, 284 de 284 cambios de sus partes y 87 de 87 nombres con letras de otros alfabetos.

## Bibliotecas conocidas y páginas guardadas

`known_libraries` carga jQuery, lodash, Vue 3 y React 18 y las usa. Se descargan en `tests/externas/bibliotecas`, con los nombres que piden `tests/paginas/bibliotecas/*.html`, y se lanza con:

```sh
cargo test -p lb-shell --test api known_libraries -- --ignored --nocapture
```

Para ver páginas de fuera, guardadas en una carpeta (cada una un `.html` o una subcarpeta con su `index.html`):

```sh
LB_PAGINAS=carpeta LB_FOTOS=salida cargo test --release -p lb-shell --test paginas capture_those -- --ignored --nocapture
```
