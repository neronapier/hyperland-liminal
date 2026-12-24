# Liminal Browser

Un navegador con motor propio, escrito en Rust desde cero para Liminal OS. **Está empezando:** todavía no sirve para navegar a diario ni para entrar en cuentas. Mientras tanto, el navegador del sistema es Firefox.

## Qué es nuestro y qué no

| Nuestro | De bibliotecas |
|:--|:--|
| Análisis de HTML, CSS y URL | TLS (`rustls`) y certificados: un fallo propio aquí expone a quien navega |
| Árbol del documento, selectores, cascada | Descompresión (gzip, brotli, zstd) y descodificación de imágenes |
| Composición de la página (*layout*) y dibujo | Lectura de fuentes, sus contornos y la unión de letras (*shaping*) |
| Motor de JavaScript y su recolector de memoria | Tablas de Unicode, protocolo de Wayland |
| HTTP, cookies, caché, procesos aislados, ventana | |

No se usa ningún motor ajeno, ni entero ni por piezas: nada de Servo (`html5ever`, `cssparser`, `selectors`, `stylo`, `taffy`), WebKit, Blink, Gecko, V8, QuickJS o Boa.

## Módulos

Cada uno solo conoce a los de su derecha.

| Módulo | Qué ofrece | Usa |
|:--|:--|:--|
| `lb-dom` | El árbol: `Document`, `NodeId`, `Element` | – |
| `lb-html` | Bytes → `Document`, también a trozos; fragmentos para `innerHTML`; `Document` → texto | dom |
| `lb-css` | Texto → hojas; documento + hojas + estado → un `ComputedStyle` por elemento | dom |
| `lb-gfx` | `DisplayList` y su paso a píxeles | – |
| `lb-text` | Elegir fuente, medir, unir letras y partir líneas | gfx |
| `lb-layout` | Documento + estilos → cajas → `DisplayList`; qué hay bajo un punto | dom, css, text, gfx |
| `lb-js` | Motor de ECMAScript, sin saber nada de páginas; objetos del anfitrión | – |
| `lb-net` | URL, HTTP(S), cookies, caché, políticas de origen | – |
| `lb-page` | Une todo: carga, eventos, temporizadores, API web para `lb-js` | todos |
| `lb-shell` | El programa `liminal-browser`: ventana, pestañas, procesos | gfx, page, net |

## Reglas

- **Una página es de un desconocido.** Ninguna entrada puede cerrar el programa, colgarlo ni agotar la memoria: sin `unwrap` sobre datos ajenos, sin recursión que dependa de la página, con límites de tamaño y profundidad.
- **Todo en Rust:** el motor, la ventana y su interfaz (sin QML, GTK ni Qt), y también las bibliotecas: ninguna escrita en C o C++ ni enlazada del sistema, salvo la libc. Única excepción, `ring`, el cifrado que usa `rustls`: lleva C y ensamblador, y las alternativas solo en Rust no están auditadas igual.
- `unsafe` está prohibido. Si un módulo lo necesita, lo permite en un solo archivo y explica por qué es correcto.
- Se siguen las normas (WHATWG, W3C, ECMA-262) y se mide con sus pruebas públicas: html5lib-tests, web-platform-tests y test262. No se guardan en el repositorio; `tests/README.md` dice cómo descargarlas.
- Los porcentajes que se publiquen salen de esas pruebas, con lo que se ha excluido.
- Lo que no está hecho se ignora como mandan las normas, no se finge.

## Probar

```bash
cd browser
cargo test
cargo run -p lb-shell -- --captura salida.png --ancho 1280 pagina.html
```
