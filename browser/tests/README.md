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

Resultado del 24 de diciembre de 2026: **11981 de 14605 (82,03 %)**. `css-align` 83,93 %, `css-animations` 52,54 %, `css-backgrounds` 90,51 %, `css-box` 91,09 %, `css-cascade` 97,12 %, `css-color` 95,24 %, `css-conditional` 95,86 %, `css-content` 86,21 %, `css-display` 70,11 %, `css-easing` 71,79 %, `css-flexbox` 85,11 %, `css-fonts` 69,74 %, `css-grid` 74,69 %, `css-images` 86,36 %, `css-lists` 88,93 %, `css-logical` 93,89 %, `css-masking` 91,10 %, `css-overflow` 76,42 %, `css-position` 87,50 %, `css-properties-values-api` 78,79 %, `css-pseudo` 87,80 %, `css-sizing` 69,97 %, `css-syntax` 100,00 %, `css-text` 66,84 %, `css-transforms` 93,20 %, `css-transitions` 93,85 %, `css-ui` 84,92 %, `css-values` 70,97 %, `css-variables` 100,00 %, `filter-effects` 84,24 %, `selectors` 82,90 %.

Fuera quedan 389 llamadas: las que calculan sus valores con JavaScript al momento y las 72 de tres páginas de `css-values` que definen su propia `test_computed_value`, con otros argumentos. También quedan fuera los casos escritos con código suelto (`test(() => …)`); los que se comparan por imagen; y los de `@keyframes` y `@counter-style` por capas, que se ven en lo pintado y tienen aquí su propia prueba. Lo que no se admite todavía cuenta como fallo: buena parte de los que faltan son de propuestas recientes (`random()`, `calc-size()`, `animation-range`, `grid-lanes`, `text-autospace`…).

## Composición y dibujo: reftests de web-platform-tests

Cada prueba son dos páginas que, dibujadas por este motor, tienen que quedar iguales punto por punto (con el margen que declare la propia prueba). Revisión `b9c850702a053dab89273929bccb65037bc7d3ba`, con las carpetas `css/…` que se quieran probar, `css/support`, `css/reference`, `fonts`, `images`, `support` y `svg`.

```bash
cd browser
cargo run --release -p lb-layout --example reftests -- tests/externas/wpt --fallos carpeta css/css-flexbox css/CSS2/floats
cargo test -p lb-layout --test reftests   # Las propias, en crates/layout/tests/pages: van siempre
```

Resultado del 24 de diciembre de 2026: **11884 de 15023 (79,1 %)**; CSS2, 5441 de 5942. `css-flexbox` 92,3 %, `CSS2` 91,5 %, `css-lists` 90,4 %, `css-transforms` 87,4 %, `css-images` 87,2 %, `css-grid` 85,5 %, `css-backgrounds` 84,7 %, `css-ui` 82,9 %, `css-position` 80,8 %, `css-sizing` 79,6 %, `css-masking` 71,3 %, `css-content` 70,7 %, `css-tables` 76,7 %, `css-align` 69,7 %, `svg` 66,4 %, `css-text` 73,0 %, `css-pseudo` 64,0 %, `css-text-decor` 63,7 %, `css-display` 61,8 %, `filter-effects` 60,5 %, `compositing` 59,6 %, `css-multicol` 58,6 %, `css-overflow` 54,1 %, `css-borders` 35,9 %, `css-inline` 20,8 %, `css-box` 5,1 %, `css-gaps` 4,3 %.

Con `LETRA_FIJA=carpeta:Familia` el corredor usa esa familia como `monospace`. Varias pruebas la necesitan de ancho fijo de verdad: con Noto Sans Mono, `css-text` y `css-tables` pasan juntas del 73,3 % al 76,9 %.

`--cambios` comprueba que recomponer y repintar solo lo que cambia da lo mismo que dibujar la página entera: 4022 de 4022 en diez carpetas (filtros, máscaras, `svg`, mezclas, fondos, desbordes, transformaciones, tablas, flex y posición).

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
calendario gregoriano, y no tiene `DurationFormat`; de monedas y escrituras, `DisplayNames` solo da el código.

### Memoria, pausas y velocidad

Medido el 24 de diciembre de 2026, con el equipo ocupado en otras cosas: los tiempos varían hasta un 10 % de una vez a
otra; la memoria y las instrucciones, casi nada. «Antes» es el motor del 23 de diciembre.

Páginas guardadas con su red y repetidas igual, a 1366×768, sin aislar. «JavaScript» es lo que baja la memoria del
proceso al cerrar el motor, en MB; la pausa es la más larga del recolector, en milisegundos:

| Página | Proceso, antes | Ahora | JavaScript, antes | Ahora | Pausa, antes | Ahora |
|---|---|---|---|---|---|---|
| El País | 447 | 157 | 127 | 50 | 26 | 5 |
| GitHub | 240 | 161 | 94 | 40 | 16 | 8 |
| BBC | 237 | 173 | 112 | 53 | 39 | 6 |
| Genbeta | 389 | 214 | 179 | 85 | 30 | 9 |
| IKEA | 287 | 211 | 117 | 52 | 39 | 6 |
| Mercado Libre | 247 | 147 | 32 | 20 | 9 | 2 |
| The Guardian | 142 | 96 | 24 | 13 | 5 | 2 |
| React | 134 | 105 | 38 | 23 | 10 | 2 |
| Wikipedia | 126 | 111 | 23 | 14 | 7 | 2 |

RPP queda fuera de la tabla porque no se carga igual cada vez: no para de pedir anuncios. JavaScript pasó de entre 264 y
386 MB a entre 97 y 139, y su pausa más larga, de 147 ms a entre 11 y 21.

Lo que más pesaba fuera de JavaScript eran las fotos abiertas: 219 de los 260 MB que El País tenía en uso. Ahora se
guarda el archivo, se abre en otro hilo cuando la foto está a dos ventanas de verse y solo queda la copia a su tamaño en
pantalla. El resto, en El País: hojas de estilo 10 MB, distribución 6, fotograma 4, estilos calculados 3 y documento 2.
En GitHub, IKEA y Genbeta mandan las hojas de estilo, de 24 a 39 MB. RPP sigue por encima: unos 385 MB, la mitad de sus
programas.

Con la ventana y todos sus procesos: el principal, el de la página y los de los marcos de otros sitios. Memoria anónima
en MB, con la página quieta y tras bajar por ella; «antes» es el mismo navegador sin las fotos perezosas. Una medida de
cada una, con la red guardada:

| Página | Procesos | Quieta, antes | Ahora | Tras bajar, antes | Ahora | Ahora, con `--marcos-juntos` |
|---|---|---|---|---|---|---|
| El País | 3 | 370 | 152 | 370 | 164 | 168 |
| RPP | 7 | 546 | 422 | 572 | 461 | 418 |
| BBC | 2 | 173 | 157 | 182 | 168 | 177 |
| Genbeta | 4 | 278 | 260 | 457 | 459 | 422 |

En El País y Genbeta, antes de bajar se acepta el aviso de cookies, que no deja moverse. Genbeta carga entonces la
publicidad: unos 200 MB son sus programas y solo 2, las fotos, así que ahí no se gana nada.

Bajar por El País entero a golpes de 160 píxeles: el peor fotograma tarda en dibujarse 4 ms, y ninguno pasa de 16.
Abriendo cada foto al llegar a ella eran 72 ms.

Velocidad, en miles de millones de instrucciones (menos es mejor), y en milisegundos frente a `node --jitless`:

| Programa | Antes | Ahora |
|---|---|---|
| React en el servidor | 5,05 | 5,40 |
| React DOM | 5,11 | 5,45 |
| jQuery | 1,77 | 1,90 |
| Vue | 3,18 | 3,40 |
| acorn, marked y lodash | 24,45 | 25,33 |
| TypeScript | 24,64 | 25,88 |

Tal como sale de Cargo, el motor calcula un 5 % más despacio que antes: es lo que cuestan las celdas en bloques. El
paquete se compila con lo aprendido al ver las páginas de `paginas/entreno`, y eso le quita un 6 %: queda un 2 % por
debajo de «Antes». Los nueve programas suman
4382 ms, por 3480 de `node --jitless`. En Octane, la nota pasa de unos 2700 a unos 2820: `SplayLatency`, que mide las
pausas, se dobla, y `Splay`, que crea objetos sin parar, baja cerca de un 20 %.

`liminal-browser --consola` escribe al acabar la carga en qué se va la memoria de los programas de la página.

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
