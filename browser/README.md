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

Las capturas se hacen con todo en un mismo proceso y no guardan nada en el disco. Con `--captura`, el programa no abre ventana.

- `tests/paginas/api`: la API web, probada por las propias páginas desde sus programas.
- `tests/esperadas`: páginas con la captura que tienen que dar, con la letra del proyecto para que salga igual en cualquier equipo. Si un cambio la mejora, `LB_ESCRIBE=1 cargo test -p lb-shell --test paginas expected` la rehace: hay que mirarla antes de guardarla.
- `crates/shell/tests/procesos.rs`: que una página que se cae, se cuelga o crece sin fin no afecta a las demás.
- `crates/shell/tests/solo_rust.rs`: que no entra ninguna biblioteca en C o C++ salvo `ring`.

## Instalar

`packages/liminal-browser` es un paquete opcional: no va en la ISO, no cambia el navegador predeterminado y no se ofrece para abrir enlaces. Su ficha en Programas viene con el paquete `liminal`.

`liminal-browser --consola https://…` escribe en la terminal lo que dicen los programas de la página, sus errores y lo que ha tardado en verse y en cargarse.

## Procesos y marcos

El proceso principal tiene la ventana, la red, las cookies y lo guardado. Cada pestaña y sitio tiene otro, sin acceso a archivos ni a la red, con 1 GB de tope; sus programas, 512 MB. Pasarse termina los programas de esa página, o la página, nunca el resto.

Un `<iframe>` de otro sitio va en su propio proceso, uno por sitio y pestaña, hasta doce; se pide sin cookies y no tiene almacenamiento. Los del mismo sitio van en el de la página, con su propio documento y su propio motor de JavaScript. En los dos casos solo se hablan con `postMessage`, también si son del mismo origen. `--marcos-juntos` los pone todos en el de la página, para comparar.

Los cuerpos comprimidos se abren en otros procesos, uno por sitio que responde, que se cierran a los ocho segundos sin uso. Las listas de certificados anulados y de sitios solo cifrados van en el paquete `liminal-browser-datos`.

Qué protege todo esto, qué no y por qué no debe usarse aún con contraseñas: [SEGURIDAD.md](SEGURIDAD.md).

## Qué falta en `lb-page` y `lb-shell`

WebGL y WebGPU, audio y vídeo, `ServiceWorker` y `SharedWorker`, imágenes AVIF, tocar desde un programa el documento de un marco, extensiones, gestor de contraseñas e impresión.

- Un `<video>` con archivo propio (`http` o `https`) lleva un botón que ofrece abrirlo en el reproductor del sistema, `mpv`. Los que monta un programa (`blob:`) y los que piden haber entrado en la web no se abren así.
- Un `Worker` se ejecuta por turnos en el hilo de su página: no la acelera, y si tarda mucho la detiene. Hay ocho por documento como mucho.
- Las animaciones y transiciones de las hojas y las de `element.animate()` se ven y avisan con sus sucesos. No se animan las propiedades propias (`--x`), y `composite` solo admite `replace`. Lo que cuelga de un elemento animado no hereda sus valores intermedios. Si dibujar la página cuesta mucho, van a menos fotogramas.
- Lo que se copia lleva también su formato, pero lo que se pega de otro programa entra como texto; no hay `ClipboardItem` ni `navigator.clipboard.write()`. Al escribir con formato no hay `designMode`. Lo que una web abre en otra pestaña con `blob:` (algunos PDF y vistas previas) no se ve; guardarlo sí funciona.
- Con `hyphens: auto` se parten palabras en español, inglés, portugués, francés, italiano, alemán, neerlandés y polaco; en los demás idiomas, solo donde lo diga la página. El tailandés y otros sin espacios se cortan sin diccionario.
- Al abrir vuelven las pestañas que había. Las cookies de sesión y `sessionStorage` no se guardan, así que algunas webs piden entrar otra vez.
- Las ventanas de `window.open` son pestañas. Quien abre y quien es abierto se hablan con `postMessage`, `closed`, `close()` y `location`; `popup.document` no existe, aunque sean del mismo origen, y si la página que abrió cambia de documento dejan de conocerse. `sessionStorage` no pasa a la ventana nueva.
- `crypto.subtle` tiene SHA, HMAC, AES-GCM (128 y 256 bits), ECDSA (P-256 y P-384), HKDF, PBKDF2 y comprobar firmas RSA. Lo demás (AES-CBC, RSA para firmar o cifrar, ECDH, Ed25519) da `NotSupportedError`. Una `CryptoKey` no se puede pasar a otra ventana ni guardar en IndexedDB.
- IndexedDB guarda hasta 128 MB por web y 16 MB por valor. Faltan `continuePrimaryKey`, `getAllRecords` y cambiar de nombre un almacén o un índice.
- No se puede enviar un `ReadableStream` como cuerpo de una petición, ni pasarlo a un `Worker`. `XMLHttpRequest` entrega la respuesta entera al final.
- Un cambio de la zona horaria del sistema lo ven las páginas que se abren después, no las que ya estaban abiertas.
