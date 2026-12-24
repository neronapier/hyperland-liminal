# Seguridad de Liminal Browser

Estado en diciembre de 2026, después de una revisión interna. Nadie de fuera lo ha revisado. **No lo uses todavía con contraseñas, bancos ni correo**; al final está lo que falta.

Se parte de lo peor: la página es hostil, controla su servidor y puede llegar a ejecutar lo que quiera dentro de su proceso.

## Qué protege

**Entre la página y el equipo**

- Cada pestaña y sitio tiene un proceso sin red, sin archivos (salvo leer las fuentes del sistema y las zonas horarias), sin poder abrir programas ni conexiones. Son tres barreras: espacios de nombres, Landlock y una lista de llamadas al sistema con sus argumentos revisados. Sin las dos últimas, la página no se abre; la primera falta en los sistemas que no dejan crearla a los usuarios.
- Ese proceso tiene 1 GB de memoria, más 256 MB para lo que dibuja, y no puede crear memoria ejecutable. No hay compilador de JavaScript a código máquina.
- El proceso principal no se fía de sus mensajes: la identidad del documento, sus cookies y su almacén los decide él. Lo que una página pide y no lee, lo que dibuja y lo que guarda tiene tope.
- El portapapeles solo se entrega después de pulsar Ctrl+V en la página o de elegir Pegar. Cada toque abre como mucho una pestaña y trae diez archivos.

**Entre sitios**

- Mismo origen, CORS, política de contenido (CSP), `X-Frame-Options`, `Referer`, contenido mixto, cookies con `SameSite`, `Secure`, `HttpOnly`, prefijos y lista de dominios públicos. Caché y conexiones separadas por sitio.
- Un marco de otro sitio no recibe cookies ni almacenamiento, y lo que envía o abre va en su nombre, no en el de la página.
- Las respuestas de otro sitio que no son imagen, estilo, guion ni fuente no llegan al proceso de la página.

- Un `Worker` va en el proceso de su página y pide en nombre del documento que lo creó: con su origen, su política de contenido (`worker-src`) y sus topes. No puede ser de otro origen. Uno hecho con `data:` tiene un origen propio, sin cookies ni almacén.
- Una dirección `blob:` solo vale en el proceso y el origen que la hicieron. Para guardarla en un archivo viaja su contenido, y la pide el navegador, no la página. No se puede abrir en una pestaña, como tampoco `data:`: enseñaría una página sin decir de quién es.
- `'strict-dynamic'` deja pasar solo los programas que añade otro ya permitido, no los que vienen escritos en la página.

- Para elegir un archivo, el proceso principal abre el diálogo del sistema: solo si se acaba de tocar la página, una vez por toque, y con el nombre del sitio en el título. La página recibe nombre, tipo, fecha y contenido, nunca la carpeta. Si mientras tanto el documento ha cambiado, no los recibe nadie. Hasta 100 MB por vez, y solo archivos corrientes.
- Una respuesta que la página lee según llega tiene 1 MB de adelanto como mucho: si la página no lee, el principal deja de leer del servidor. Decir que se ha leído de más no abre más hueco. Hasta 200 a la vez por página y 256 MB sin leer.
- Un `WebSocket` lo abre el proceso principal con las mismas reglas que una petición: `connect-src`, sin cifrar desde una página cifrada no, red local no, y las cookies y el origen del documento que él conoce, no los que diga la página. La respuesta tiene que ser exacta; no sigue redirecciones ni acepta extensiones. Mensajes de hasta 64 MB, con el mismo adelanto que las respuestas, y 128 MB sin enviar.
- Una ventana que abre una página («Entrar con…») es otra pestaña con su proceso. Lo que se dicen pasa por el principal, que pone el origen de quien habla y solo lo entrega si el destino tiene el origen pedido. Ninguna ve la dirección de la otra si no son del mismo origen, y la abierta no puede llevar a otro sitio ni cerrar a la de otro origen que la abrió. Se cumple `Cross-Origin-Opener-Policy`. Desde un marco encerrado no se abren. Una página solo cierra lo que abrió una página. Cada mensaje, hasta 16 MB; con 64 MB sin leer, se pierden.
- `crypto.subtle` solo existe en páginas cifradas o de este equipo. Las cuentas las hace `ring`, dentro del proceso de la página. Una clave no extraíble no se le entrega a la página, pero está en su memoria.
- Las bases de datos de IndexedDB las lleva el proceso principal, en un hilo por origen, y el origen lo decide él. Un marco de otro sitio tiene las suyas, en memoria, y se van con él. Para el principal, claves y valores son bytes que no interpreta. Hasta 128 MB por origen, 2 GB en disco entre todos y 256 MB en memoria; lo que pasa de ahí da `QuotaExceededError`. Se borran con los datos de navegación.

**En la red**

- Certificados comprobados con las autoridades del sistema. Un certificado que no vale no se puede saltar. HSTS.
- Una página de internet no puede pedir nada a este equipo ni a la red de casa, tampoco con un nombre que cambie de dirección. Un enlace normal hacia ellos sí se puede seguir.
- Cabeceras, cuerpos comprimidos y todo lo que llega a la vez tienen tope.
- Los cuerpos comprimidos se abren en un proceso aparte por cada sitio que responde, no en el principal. No tiene red ni un solo archivo, ni las fuentes. El principal y él se hablan por turnos: solo dice «más», «toma estos bytes», «fin» o «no vale», y lo que no sea eso corta la respuesta. Quien se haga con él puede cambiar las respuestas de su propio sitio, que ya eran suyas. Hasta 32 cuerpos y 512 MB por proceso, ocho procesos por sitio y 64 en total; se cierran a los ocho segundos sin trabajo. Si no se puede abrir, la respuesta falla: no se descomprime en el principal.

**A la vista**

- Los nombres con letras de otros alfabetos se enseñan en su forma `xn--`. Si un nombre no cabe en la barra, se ve su final, que es la parte que dice de quién es.
- La página no puede ponerse a pantalla completa ni dibujar fuera de su sitio.

## Qué no protege

- **Los marcos de otro sitio comparten proceso con la página.** Los separa el motor, no el sistema. Quien se haga con el proceso desde un anuncio puede ver esa página, leer sus cookies que no sean `HttpOnly` y su almacén, y pedir en su nombre. No llega a otras pestañas ni a los archivos.
- Un proceso tomado puede averiguar si existe un archivo con un nombre dado, aunque no leerlo.
- La cabecera de política de contenido que traiga el archivo de un `Worker` solo se aplica dentro del proceso de página; el principal aplica la del documento.
- Los canales laterales del procesador (tipo Spectre) no se han estudiado.
- Certificados revocados: no se consultan. No hay lista previa de sitios con HSTS, así que la primera visita a uno escrito con `http://` puede ir sin cifrar. Lo que se escribe en la barra sin `https://` se prueba cifrado y, si el sitio no contesta así, sin cifrar; la barra lo dice.
- No hay avisos de sitios peligrosos ni de archivos bajados que lo sean. Los archivos no quedan ejecutables. Una descarga sin fin puede llenar el disco.
- Una página puede gastar procesador, repetir avisos y llenar el historial de su pestaña.
- `sandbox` en un marco quita origen, guiones y salir de la página; las opciones de ventanas, formularios y avisos se ignoran.
- `--captura` abre la página sin encierro: solo para páginas propias.
- Las pestañas abiertas se guardan en el perfil (`sesion.json`) con sus direcciones, títulos, posición y `history.state`, sin nombres ni claves de la dirección. Borrar los datos deja solo lo que se ve en cada una.
- Lo guardado en el perfil no está cifrado. Lo protege la cuenta del usuario.

## Los marcos de otro sitio: diseño

Hoy los marcos comparten proceso con la página que los tiene. Esto es lo que lo cambia, por etapas y detrás de un interruptor (`--marcos-aparte`) hasta que todo salga igual con él que sin él.

**Quién va dónde.** Cada pestaña tiene su proceso y, además, uno por cada sitio distinto que aparezca en sus marcos. Dos anuncios del mismo sitio en la misma pestaña comparten el suyo; el mismo sitio en dos pestañas, no. Lo decide el proceso principal al llegar la respuesta, por la dirección final, después de las redirecciones: ni la página ni el marco lo eligen. `srcdoc`, `about:blank`, `data:` y los marcos del mismo sitio siguen con quien los escribió. Hasta 12 procesos de marcos por pestaña; los sitios que no quepan comparten el último entre ellos, nunca con la página.

**Lo que nunca llega a la página:** el cuerpo ni las cabeceras de la respuesta. Se le dice «lo que pediste vive en otra parte, con este número».

**Lo que se dicen**, siempre a través del principal, que comprueba que quien habla es quien tiene ese marco:

| De | A | Qué |
| --- | --- | --- |
| Página | Marco | tamaño, si se ve y si tiene el foco; ratón, teclado y edición; «ya he pintado tu dibujo»; «ya no estás» |
| Marco | Página | su dibujo (los píxeles que han cambiado, uno cada vez), «he terminado de cargar», «esta rueda no la uso» |
| Los dos | Los dos | `postMessage`, con el origen que pone el principal y solo si el destino tiene el pedido; llevar al otro a una dirección |

- El dibujo entra en el de la página como una imagen, así recortes, transparencias y lo que haya encima salen bien. La página ve los píxeles del marco. No es más de lo que ya podría hacer: el marco se pide sin cookies, luego su contenido es público, y una página tomada podría pintar un marco falso igual. **Si algún día los marcos reciben cookies, habrá que componer en el principal antes.**
- El ratón y el teclado llegan al marco a través de la página, por lo mismo. Pero que la persona ha tocado algo solo vale si el principal acaba de mandar ese toque a la pestaña: una página tomada no puede fingir toques para que un marco abra ventanas, y un marco no gasta más ventanas ni diálogos que los de la pestaña.
- Escala, tema y zoom los pone el principal, no la página. El tamaño tiene tope (24 millones de píxeles).
- Si un marco cambia de dirección, la pide el principal en nombre del documento que lo pidió, y vuelve a decidir dónde va. Título, historial, diálogos, menú y descargas de un marco se ignoran, como siempre.
- Si el proceso de unos marcos se cae, en su sitio se dice que no se pueden mostrar, y la página sigue. Si se cae el de la página, se van todos.

## Código `unsafe`

Los módulos propios lo tienen prohibido por el compilador, menos una función de `crates/shell/src/trim.rs`: llama a `malloc_trim`, de la biblioteca de C, para devolver al sistema la memoria que la página ha soltado. No recibe datos de la página. Estas dependencias lo usan y tratan datos de la página:

| Dependencia | Dónde | Proceso |
| --- | --- | --- |
| `ring` | Cifrado, `crypto.subtle` | Los dos |
| `zlib-rs` | Cuerpos comprimidos, `DecompressionStream` | El de descomprimir y la página |
| `brotli-decompressor`, `ruzstd` | Cuerpos comprimidos | El de descomprimir |
| `memchr`, `idna` | Texto y nombres | Los dos |
| `zune-jpeg`, `encoding_rs`, `simdutf8` | Imágenes y texto | Página |

PNG, GIF, WebP y las fuentes se leen con bibliotecas que también lo prohíben. `cargo audit` no da avisos para las 210 dependencias (24 de diciembre de 2026).

## Cómo se prueba

- `crates/net/tests/seguridad.rs` y `crates/shell/tests/seguridad.rs`: un fallo corregido, una prueba.
- `crates/shell/tests/azar.rs` y `crates/net/src/azar.rs`: páginas, programas, imágenes, fuentes y respuestas hechas al azar. Para buscar más tiempo: `SEGUNDOS=600 SEMILLA=1000000 cargo test -p lb-shell --test azar`.
- `crates/shell/src/sandbox.rs`: qué llamadas y argumentos deja pasar el filtro.

## Qué falta para usarlo con contraseñas

1. Un proceso para cada sitio también dentro de una página: componer el dibujo de varios procesos y pasar por el principal los toques y `postMessage`.
2. Leer HTTP y TLS fuera del proceso principal, que es el que tiene las cookies. Descomprimir ya se hace fuera.
3. Una carpeta raíz vacía para el proceso de página.
4. Certificados revocados y lista previa de HSTS.
5. Búsqueda de fallos continua, con cobertura y durante semanas, no segundos.
6. Una forma de publicar un arreglo en horas y de que llegue a todos.
7. Una revisión de alguien ajeno al proyecto.
