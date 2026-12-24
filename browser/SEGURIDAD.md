# Seguridad de Liminal Browser

Estado en diciembre de 2026, después de una revisión interna. Nadie de fuera lo ha revisado. **No lo uses todavía con contraseñas, bancos ni correo**; al final está lo que falta.

Se parte de lo peor: la página es hostil, controla su servidor y puede llegar a ejecutar lo que quiera dentro de su proceso.

## Qué protege

**Entre la página y el equipo**

- Cada pestaña y sitio tiene un proceso sin red, sin archivos (salvo leer las fuentes del sistema y las zonas horarias), sin poder abrir programas ni conexiones. Son tres barreras: espacios de nombres, Landlock y una lista de llamadas al sistema con sus argumentos revisados. Sin las dos últimas, la página no se abre; la primera falta en los sistemas que no dejan crearla a los usuarios. Con la primera, su disco solo contiene las fuentes y las zonas horarias: del resto no ve ni los nombres.
- Los archivos que tuviera abiertos quien lanzó el navegador (un terminal, otro programa) no llegan a ningún proceso encerrado: el principal los marca para no pasarlos, y cada uno cierra al nacer todo lo que no es suyo. Si no puede, no hay página.
- Ese proceso tiene 1 GB de memoria, más 256 MB para lo que dibuja, y no puede crear memoria ejecutable. No hay compilador de JavaScript a código máquina.
- El proceso principal no se fía de sus mensajes: la identidad del documento, sus cookies y su almacén los decide él. Lo que una página pide y no lee, lo que dibuja y lo que guarda tiene tope.
- El portapapeles solo se entrega después de pulsar Ctrl+V en la página o de elegir Pegar. Cada toque abre como mucho una pestaña y trae diez archivos.

**Entre sitios**

- Los marcos de otro sitio tienen su propio proceso, con las mismas barreras. Un anuncio que se haga con el suyo no llega a la página que lo enseña: ni a su contenido, ni a sus cookies, ni a su almacén. Cómo se hablan está más abajo.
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

- Certificados comprobados con las autoridades del sistema. Un certificado que no vale no se puede saltar. HSTS, también en la primera visita para los sitios de la lista que trae.
- Los certificados anulados se buscan en una lista que está en el equipo. No se pregunta a nadie, porque sería contar qué se visita. Se mira al terminar el saludo y antes de pedir nada.
- Una página de internet no puede pedir nada a este equipo ni a la red de casa, tampoco con un nombre que cambie de dirección. Un enlace normal hacia ellos sí se puede seguir.
- Cabeceras, cuerpos comprimidos y todo lo que llega a la vez tienen tope.
- Los cuerpos comprimidos se abren en un proceso aparte por cada sitio que responde, no en el principal. No tiene red ni un solo archivo, ni las fuentes. El principal y él se hablan por turnos: solo dice «más», «toma estos bytes», «fin» o «no vale», y lo que no sea eso corta la respuesta. Quien se haga con él puede cambiar las respuestas de su propio sitio, que ya eran suyas. Hasta 32 cuerpos y 512 MB por proceso, ocho procesos por sitio y 64 en total; se cierran a los ocho segundos sin trabajo. Si no se puede abrir, la respuesta falla: no se descomprime en el principal.

**A la vista**

- Los nombres con letras de otros alfabetos se enseñan en su forma `xn--`. Si un nombre no cabe en la barra, se ve su final, que es la parte que dice de quién es.
- La página no puede ponerse a pantalla completa ni dibujar fuera de su sitio.

## Qué no protege

- Los marcos del mismo sitio que la página, los de `srcdoc`, `data:` y `about:blank`, y los que lleven `sandbox` del mismo sitio siguen en el proceso de la página: los separa el motor, no el sistema.
- La página recibe los píxeles de los marcos de otro sitio, y sus toques pasan por ella. Quien se haga con el proceso de la página puede ver lo que enseña el marco, aunque no su contenido ni su dirección.
- Si una pestaña tiene marcos de más de 12 sitios, los que sobran comparten entre ellos el último proceso.
- En los sistemas que no dejan a los usuarios crear espacios de nombres, un proceso tomado puede saber si existe un archivo con un nombre dado, su tamaño y su fecha, aunque no leerlo. También lee `/etc/localtime`, que ahí es otro nombre de la zona horaria, algo que cualquier página ya sabe.
- La cabecera de política de contenido que traiga el archivo de un `Worker` solo se aplica dentro del proceso de página; el principal aplica la del documento.
- Los canales laterales del procesador (tipo Spectre) no se han estudiado.
- Un certificado anulado después de la última lista, o que no esté en los registros públicos que ella cubre, se da por bueno. Lo que se escribe en la barra sin `https://` se prueba cifrado y, si el sitio no contesta así, sin cifrar; la barra lo dice.
- No hay avisos de sitios peligrosos ni de archivos bajados que lo sean. Los archivos no quedan ejecutables. Una descarga sin fin puede llenar el disco.
- Una página puede gastar procesador, repetir avisos y llenar el historial de su pestaña.
- `sandbox` en un marco quita origen, guiones y salir de la página. Las opciones de formularios y avisos se ignoran, y la de ventanas solo se cumple en los marcos con proceso propio.
- «Abrir en el reproductor» arranca `mpv` fuera del encierro, con una dirección que ha elegido la página: sus descodificadores leen lo que mande ese sitio. Solo ocurre al elegirlo en el menú del navegador, solo con `http` o `https` y con opciones fijas; no recibe cookies.
- `--captura` abre la página sin encierro: solo para páginas propias.
- Las pestañas abiertas se guardan en el perfil (`sesion.json`) con sus direcciones, títulos, posición y `history.state`, sin nombres ni claves de la dirección. Borrar los datos deja solo lo que se ve en cada una.
- Lo guardado en el perfil no está cifrado. Lo protege la cuenta del usuario.

## Los marcos de otro sitio

`--marcos-juntos` los devuelve al proceso de la página. Solo sirve para comparar y para saber de quién es un fallo.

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

## Las listas que trae

Van en el paquete `liminal-browser-datos`, que se prepara con `cargo run --release -p lb-net --example datos`. Se descargan con el propio navegador, sin ningún dato de quien lo hace. Cifras del 24 de diciembre de 2026:

| Lista | De dónde sale | Ocupa |
| --- | --- | --- |
| Certificados anulados | CRLite, que Mozilla publica para Firefox cada doce horas: la última lista entera y lo añadido desde entonces (46 partes) | 17,3 MB; entre 7 y 17, según lo que haga de la última entera |
| Intermedios anulados | OneCRL, también de Mozilla (947) | 30 KB, en el mismo archivo |
| Sitios solo cifrados | La de Firefox, que sale de la de Chromium (128 732) | 0,8 MB |

- **Cómo se renuevan:** con un paquete nuevo, sin compilar el navegador. Conviene cada semana. El navegador no las descarga por su cuenta.
- **Si se hacen viejas:** la de anulados sigue valiendo para lo que sabía, y no da falsas alarmas con certificados más nuevos: de esos no dice nada. A los 45 días, el panel del candado avisa. La de sitios cifrados deja de contar en la fecha que trae (23 de abril de 2027).
- **Si faltan:** se navega igual, y el panel del candado dice que no se sabe si el certificado fue anulado.
- Al preparar el paquete se comprueba el SHA-256 de cada parte, pero no la firma con la que Mozilla las publica: se confía en su servidor y en HTTPS.
- La lectura es propia. En 60 000 certificados al azar da lo mismo que la biblioteca de Mozilla, y tarda 11 µs en cada uno.

## Código `unsafe`

Los módulos propios lo tienen prohibido por el compilador, menos en dos archivos. `crates/shell/src/trim.rs` llama a `malloc_trim` y `mallopt`, de la biblioteca de C, para devolver al sistema la memoria que la página ha soltado. `crates/shell/src/inherited.rs` cierra o marca los archivos heredados, antes de abrir ninguno propio. Ninguno recibe datos de la página. Estas dependencias lo usan y tratan datos de la página:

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
- `crates/shell/tests/hostil.rs`: un programa hostil ocupa el sitio de la página, con sus mismas barreras, y lo intenta todo: archivos, procesos, memoria, todas las llamadas al sistema, los datos de otros documentos, el marco de otro sitio y mensajes falsos. La prueba falla si consigue algo que no esté escrito. Hoy consigue lo que ya es suyo: su memoria, su documento con las cookies que no son `HttpOnly` y su almacén, las fuentes, la hora con su zona y gastar procesador. En esa prueba está el otro `unsafe` del navegador, para llamar al sistema sin pasar por ninguna biblioteca; no va en el programa.
- `crates/shell/tests/marcos.rs`: las mismas páginas con los marcos dentro y aparte.
- `crates/shell/src/sandbox.rs`: qué llamadas y argumentos deja pasar el filtro.

## Qué falta para usarlo con contraseñas

1. Leer HTTP y TLS fuera del proceso principal, que es el que tiene las cookies. Descomprimir ya se hace fuera.
2. Publicar cada semana las listas de certificados, y comprobar la firma de Mozilla.
3. Búsqueda de fallos continua, con cobertura y durante semanas, no segundos.
4. Una forma de publicar un arreglo en horas y de que llegue a todos.
5. Una revisión de alguien ajeno al proyecto.
