# Cambios

Cambios de Liminal OS y de Umbra, su escritorio, respecto a [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland), commit `21733c3`.

## Próxima versión

Nace **Liminal OS**, un sistema completo basado en Arch Linux con este escritorio, que pasa a llamarse **Umbra**. Quien ya lo usa sobre Arch puede seguir igual.

### Seguridad

Incluye los arreglos de la [0.2.1](#021-seguridad-23-de-diciembre-de-2026), y además:

- La contraseña del Wi-Fi ya no queda a la vista de otros programas mientras se conecta.
- El teclado en pantalla ya no necesita que tu usuario pueda leer todo lo que se teclea en el equipo.
- Cerrar el aviso de contraseña ya no cuenta como intento fallido: diez avisos cerrados, incluso desde otra cuenta, dejaban al administrador sin poder entrar.
- Un programa malicioso con tu cuenta ya no puede colar archivos en el sistema al volver a una copia, ni influir en los permisos de lo que se crea con tu contraseña de administrador.
- Al eliminar una cuenta y conservar sus archivos, solo el administrador puede abrirlos.

### Liminal OS

- Se prueba desde el USB sin instalar nada, con el escritorio completo.
- Instalador propio, en español, con mapa, prueba de teclado y vista previa del disco antes y después. Puede compartir el disco con otro sistema, reemplazar una partición, borrar el disco o dejarte elegir las particiones, y cifrar el sistema.
- Hasta que confirmas en el resumen no cambia nada. Avisa si Secure Boot está activado, si un disco está fallando o si vas a borrar el arranque de otro sistema.
- Si la instalación se corta, el equipo lo dice al encender y explica qué hacer, en vez de quedarse a medias sin arrancar. Al repetirla se aprovecha la partición de arranque que ya se había creado.
- Si otro programa tiene abierto el disco al instalar, el instalador espera; si no lo suelta, lo dice sin haber escrito nada.
- Los programas adicionales enseñan lo que se descarga y lo que ocupan instalados; antes el tamaño instalado aparecía como descarga.
- Menú de arranque, animación de inicio y pantalla de entrada con la misma imagen.
- Cortafuegos activado de fábrica.
- Clave de recuperación del disco cifrado: el instalador la enseña al terminar, con su código QR, y la guarda en una memoria USB, cuyo nombre sigue a la vista después de sacarla. Abre el disco si olvidas la contraseña.
- Al encender, el equipo pide la contraseña del disco o la clave de recuperación hasta que una sea correcta, con el teclado elegido al instalar.
- Las impresoras modernas, de red o USB, se añaden sin instalar controladores.
- Necesita UEFI y Secure Boot desactivado. Las pruebas se han hecho en máquinas virtuales: faltan por probar en equipos físicos NVIDIA, los juegos, la suspensión, la hibernación, el Wi-Fi, el Bluetooth, las impresoras y los escáneres. Compartir el equipo con Windows no tiene soporte.

### Programas y copias del sistema

- Programas: una ventana para buscar, instalar, quitar y actualizar, sin terminal. Se puede cancelar mientras descarga. Los que traen el idioma aparte, como LibreOffice, se instalan en el tuyo.
- Antes de cada cambio se guarda una copia del sistema, si el disco usa Btrfs. Se vuelve a ella desde Programas o desde el menú de arranque.
- Si se va la luz a medias, el equipo arranca solo en la última copia buena y lo avisa.
- Al actualizar Umbra, la interfaz nueva se estrena al cerrar la sesión y volver a entrar. Lo que hayas modificado se conserva.
- Después de actualizar el núcleo, lo que conectes sigue funcionando hasta que reinicies.
- Una descarga estropeada o un repositorio de Liminal OS que no responde ya no impiden instalar y actualizar lo demás.
- Volver a una versión anterior del núcleo y actualizar después ya no falla.

### Configuración

- Páginas nuevas para red, Bluetooth, sonido, pantallas, teclado y ratón, energía, fecha, alarmas, calendario, usuarios, idioma, almacenamiento y accesibilidad, con un buscador que las encuentra por varias palabras.
- «Impresoras» permite añadirlas, probarlas, ver su cola y quitarlas. También hay páginas para el escáner y el cortafuegos.
- Almacenamiento cambia la contraseña del disco cifrado y crea otra clave de recuperación. Un corte de luz a medias no deja el disco sin una clave que valga.
- Energía permite hibernar: reserva el espacio en el disco y lo devuelve al desactivarlo. El botón solo sale en el menú de sesión si después se puede volver; antes salía siempre y no funcionaba.
- Al volver de hibernar, algunos equipos con chipset Intel se reiniciaban a los pocos segundos y se perdía lo abierto. Ya no.
- VPN de OpenVPN: dos perfiles con el mismo nombre ya no se pisan las claves, avisa si falta un archivo del perfil y puedes elegir si todo internet pasa por ella.
- Eliminar una cuenta cierra lo que dejó abierto y borra también su fondo y sus colores de la pantalla de entrada. No deja eliminar al último administrador.
- «Cambiar de usuario» vuelve al menú de sesión, y al regresar a tu sesión solo pide la contraseña una vez.
- «Copias de seguridad»: tus carpetas, cifradas en un disco externo, cada hora, día o semana. Se recuperan archivos sueltos o todo.
- «Firmware»: actualiza la placa, los discos y los accesorios cuyo fabricante publica en LVFS. Dice qué corrige cada versión y si pide reiniciar, comprueba la corriente e impide apagar o suspender mientras escribe. Avisa si Windows usa BitLocker. No envía informes si no lo pides.

### Aplicaciones propias

- Archivos, el administrador de archivos. Se abre con `Super+E` y maneja discos, comprimidos y papelera.
- Imágenes, Calculadora, Cámara, Grabadora de voz y Escáner. Imágenes también recorta, gira y guarda, y enseña e instala tipografías.
- Compartir pantalla abre una ventana propia para elegir la pantalla o la ventana, también en equipos sin aceleración 3D.
- Cada tipo de archivo corriente se abre con un solo programa. Si falta el adecuado, «Abrir con» dice cuál hace falta y lo instala, también con lo que descargas en el navegador.
- Dolphin, Gwenview y Kate dejan de venir incluidos.

### Juegos

- Página «Juegos» en la configuración: enseña la tarjeta gráfica, su controlador y los mandos, e instala el controlador de NVIDIA o Steam con sus herramientas.
- El controlador de NVIDIA se elige por la generación de la tarjeta: el de NVIDIA desde GTX 16 y RTX 20, y el libre en las anteriores.
- Los juegos se reconocen al abrirse: sin animaciones ni efectos encima, sin que se apague la pantalla y con GameMode si está instalado. También los de los repositorios, no solo los de Steam.
- Steam sale en tu idioma desde la primera vez, y la página avisa mientras se abre, que tarda alrededor de un minuto.

### Nombre e imagen

- Símbolos, iconos y cinco fondos propios. Con el de fábrica, los colores salen del albaricoque de la marca en lugar del malva.
- La orden sigue siendo `liminal` y las carpetas de ajustes no cambian. Si ya tenías Umbra instalado, se conserva el icono de la barra que hubiera en tus ajustes.
- Ventana de bienvenida nueva: aspecto, barra y atajos esenciales. Se abre con `Super+Shift+F1`.
- «Acerca de» muestra Umbra y, aparte, los créditos del proyecto original.
- La web presenta Liminal OS y trae una guía para quien no conoce Linux, con la clave de recuperación, la hibernación y la vuelta a una copia.

### Corregido

- `Alt+F4` cierra la ventana.
- La pantalla de entrada vuelve a salir si una sesión se cierra a la fuerza; antes quedaba en negro.
- El registro del arranque ya no crece sin límite.
- El buscador encuentra las páginas de Configuración, y solo ofrece ejecutar una orden si empieza por `$` o es un programa que existe.
- Las capturas se guardan en «Capturas de pantalla» si el sistema está en español. Las anteriores se quedan donde estaban.
- La barra y los avisos dicen el nombre de cada programa, no su identificador.
- Grabar una zona funciona también con los paneles Waffle.
- El aviso de carga completa dice «Nunca» en vez de 101.
- El instalador propone el español del país de la zona horaria.
- Menú de sesión: «Cambiar de usuario», si hay más de una cuenta.
- Los atajos para ensanchar y estrechar una ventana funcionan en cualquier teclado: son las dos teclas a la derecha de la L.
- En Archivos, Intro abre el resultado de la búsqueda si solo queda uno.
- La interfaz ya no pasa por la shell para trabajar: capturas, portapapeles, red y brillo responden igual o más rápido, y quedan siete programas menos por instalar.
- La lista de atajos sale traducida y entera también en 1366×768. Se abre con `Super+F1` y, en los teclados con la barra en el 7, con `Super+/`.
- La primera terminal ya no muestra las novedades de fish.
- El diálogo del llavero no aparece al iniciar la sesión.
- Al iniciar la sesión ya no se ve un instante en inglés, y el puntero espera a que esté la barra.
- Una cuenta con el fondo o los colores dañados ya no impide que entren las demás.
- Si la interfaz se cierra por un fallo, vuelve a abrirse sola en un momento, también con la pantalla bloqueada. También si se queda sin conexión con la pantalla, y ya no sale una ventana en inglés para informar del fallo.
- El chat de IA ya no mezcla dos respuestas y entiende las herramientas de los modelos en formato OpenAI y de Ollama.
- El selector de fondos enseña también los vídeos, y sus miniaturas son correctas con la pantalla escalada.
- Los errores salen en el idioma de la interfaz y sin mensajes internos.
- La pantalla de bloqueo dice tu nombre, no el de la cuenta.
- «Reducir el movimiento» ya no aparece como Modo juego encendido.
- El aviso de contraseña dice de qué administrador es y, si hay varios, deja elegir otro.
- En un equipo lento, una letra de la contraseña ya no se escribe dos veces en la pantalla de bloqueo ni al iniciar la sesión.
- La pantalla de bloqueo dice cuánto falta cuando la cuenta se bloquea por demasiados intentos.
- El fondo y la vista general se ajustan al cambiar la resolución o la escala de la pantalla.
- El panel derecho cabe en pantallas bajas.
- La página «Cortafuegos» ya no dice que está apagado cuando no ha podido leer su estado.
- Grabar una zona de la pantalla acierta también con escala y con varias pantallas. Con los paneles Waffle, elegir una ventana también.
- Un texto copiado que empiece por «BMW», «P1» o «GIF89a» ya no se guarda en el historial como si fuera una imagen.
- Si desenchufas una pantalla mientras pruebas una disposición, las demás vuelven a como estaban.
- Calendario: «el segundo martes de cada mes» cae en su día, y una repetición movida ya no sale dos veces al importar.
- «Abrir terminal» en Archivos usa el terminal que has elegido.
- El traductor de pantalla ya no espera sin fin cuando no hay texto.
- La batería se lee en tu idioma en la pantalla de bloqueo.
- Imágenes ya no guarda encima de un TIFF de varias páginas o un WebP animado: solo quedaba la primera.
- En portátiles con dos tarjetas, la barra ya no mantiene despierta la NVIDIA ni la despierta para leer su uso.
- El nombre de la red Wi-Fi se ve también cuando no tiene salida a internet.
- Cambiar de estilo de paneles con la pantalla bloqueada ya no deja la sesión sin pantalla de desbloqueo.
- Al cambiar la zona horaria o la hora, todos los relojes y calendarios se ponen al día en el acto.
- Todo se maneja con el teclado: Tab recorre los controles y enseña dónde está, Intro pulsa y Esc cierra también la música, los menús de la bandeja y los avisos de contraseña. Tab ya no se escribe en los campos de Configuración ni se sale de los diálogos.
- IA «Solo local»: admite un servidor de tu red, y nada sale a internet aunque antes usaras un modelo en línea. Si el servidor no responde, lo dice sin culpar a internet.
- Menú de sesión: solo se resalta un botón, el del teclado o el del ratón.
- La barra ya no repite el nombre del programa cuando la ventana se llama igual.
- Cerrar una ventana con la vista general abierta ya no cierra a veces la barra y los paneles.
- El aviso de que usas una copia anterior del sistema desaparece al volver al de siempre, también si lo guardó una versión anterior.
- Paneles Waffle: Tab enseña dónde está, Intro pulsa, y los menús se recorren con las flechas y se cierran con Esc. En el menú de apagado se ve la opción elegida.
- Paneles Waffle: volver a pulsar Super mientras se cierra el menú Inicio lo abre otra vez, y ya no sale una casilla vacía por un programa que no está.
- En Cámara e Imágenes, Espacio e Intro pulsan el botón elegido con Tab en vez de hacer otra foto o pasar de imagen.
- La tabla de elementos sale en español.
- Traductor: se ven los botones de copiar, buscar, pegar y borrar, y «Automático» traduce al idioma de la interfaz en vez de devolver el mismo texto.

### Atajos y velocidad

Revisión de los 193 atajos, pulsados uno a uno en máquinas virtuales, y más velocidad con el mismo resultado.

- Con poca memoria caben más programas abiertos: la que no se usa se guarda comprimida.
- La interfaz ya no ocupa más memoria cada hora de uso: devuelve la que se libera al cerrar los paneles.
- El escritorio lanza muchos menos programas auxiliares y gasta menos procesador al cambiar de ventana y de espacio.
- El registro del sistema no pasa de 500 MB.

#### Más rápido
- Sacar los colores de un fondo 4K: de 100 a 27 ms; cambiar de fondo por completo: de 269 a 161 ms.
- Buscar la zona despejada para el reloj: de 83 a 33 ms. Detectar las zonas de una captura 4K: de 100 a 48 ms.
- Super+Shift+S ya no comprime la captura temporal, lo que más retrasaba el selector.

#### Corregido
- Super+Shift+X (texto de la pantalla) vaciaba el portapapeles, también al cancelar. Las reservas de Super+V y Super+Shift+S lo vaciaban al cancelar.
- Super+Alt+Espacio podía dejar la ventana flotante bajo la barra o fuera de la pantalla.
- Super+número se ejecutaba dos veces. Ahora va por la posición de la tecla, igual que Super+Alt+número. Si en `custom/keybinds.lua` quitabas `SUPER + 1`, ahora es `SUPER + code:10`.
- Los atajos con Super escribían su letra en la contraseña de la pantalla de bloqueo.
- Familia «waffle»: Super abre el menú Inicio, que ya cabe en pantallas de 900 píxeles de alto.
- La lista de atajos (Super+/) se cierra con Esc y se desplaza con la rueda.
- Recortar con un clic una ventana a pantalla completa no copiaba nada.
- La grabación no se detenía con la pantalla quieta.
- El fondo aleatorio repetía el actual o elegía una carpeta.
- El traductor de pantalla salía en negro la primera vez y esperaba sin fin con el llavero cerrado.
- Super+Punto con el portapapeles abierto pasa a los emojis en vez de cerrarlo.
- Avisos claros cuando falta el gestor de archivos (Super+E) u Ollama.
- Programas también busca, instala, actualiza y quita los de Flathub, cuando lo pides. Dice de dónde viene cada uno, si su autor está verificado y a qué puede acceder; si está en los dos sitios, recomienda el de Arch.
- Almacenamiento cuenta los programas de Flathub como aplicaciones y no como archivos tuyos. Las copias de seguridad los dejan fuera, pero guardan sus datos.
- Las NVIDIA GTX 750, 900 y 1000 podrán usar la serie 580 del controlador cuando se publique el repositorio de Liminal OS. Si su módulo no se puede preparar para el núcleo, el equipo arranca con el controlador libre.

#### Equipo
- Almacenamiento enseña la salud de cada disco, su temperatura, sus horas y su desgaste, y el sistema avisa una vez si alguno empieza a fallar.
- «Informe de errores», en Acerca de este equipo: reúne lo necesario para pedir ayuda, sin nombres, redes, direcciones, números de serie ni contraseñas. Se lee antes de guardarlo y no se envía a ninguna parte.
- El núcleo LTS se instala y se quita desde Configuración, y aparece en el menú de arranque. El que está en uso no se puede quitar.
- Huella dactilar, si hay lector: se registra, se prueba y se borra en Usuarios, y sirve para desbloquear y para dar permiso.
- Compartir internet por Wi-Fi, con nombre, contraseña y código QR. El cortafuegos no abre nada más del equipo.
- Límite de carga de la batería, en Energía, si el equipo lo admite. Se conserva al reiniciar.
- HDR en Pantallas, si la pantalla lo admite, con la misma confirmación de 15 segundos.
- La pantalla gira sola en los equipos con sensor.
- El menú de arranque espera 3 segundos en vez de 5 cuando hay otro sistema.
- El medidor de la tarjeta NVIDIA solo la consulta mientras está a la vista, y no despierta la que duerme.
- Carpetas de red en Archivos: Windows, NAS (SMB) y SFTP, con los equipos de la red a la vista. La contraseña se puede guardar en el depósito de claves.
- Un servidor que deja de responder no congela la ventana: avisa, y se puede volver a conectar y seguir con la copia.
- SFTP enseña la huella del servidor la primera vez y no se conecta si cambia.
- Móviles por USB en Archivos: ver, copiar en los dos sentidos y expulsar.
- El lanzador encuentra archivos por su nombre, sin distinguir tildes ni mayúsculas. Ctrl+Intro abre su carpeta. Se desactiva en Configuración, Servicios.
- Liminal Browser, un navegador con motor propio, está en desarrollo. No viene instalado: Firefox sigue siendo el navegador. Es un paquete aparte, `liminal-browser`, de unos 20 MB: aparecerá en Programas cuando se publique el repositorio de Liminal. Todavía no es para contraseñas.
- Liminal Browser vuelve a abrir las pestañas que tenías, en el mismo punto, aunque se haya cerrado de golpe.
- En Liminal Browser funcionan las webs que envían datos poco a poco o en directo, como chats y avisos.
- En Liminal Browser puedes adjuntar archivos: se eligen en la ventana del sistema, y la web solo recibe los que eliges.
- En Liminal Browser funcionan los botones «Entrar con…» que abren otra web y vuelven solos.
- Liminal Browser cifra, firma y guarda datos para las webs que lo piden (Web Crypto e IndexedDB), con un límite de espacio por web.
- Liminal Browser gasta menos memoria en las webs con muchos programas y ya no se para un instante mientras la limpia.
- Liminal Browser gasta menos de la mitad de memoria en las webs con muchas fotos y las carga antes.
- En Liminal Browser, un vídeo suelto se puede abrir en el reproductor: tiene un botón encima. Los de YouTube y parecidos, no.
- En Liminal Browser, los anuncios y demás marcos de otras webs van en su propio proceso: si uno falla, la página sigue, y si es malicioso no llega a ella.
- Liminal Browser rechaza los certificados anulados y abre cifrados, desde la primera visita, los sitios que solo se deben visitar así. No pregunta a nadie: las listas van en el paquete `liminal-browser-datos`.
- En Liminal Browser, una pestaña que se dejaba justo al empezar a verse ya no se queda en blanco al volver a ella.
- Los otros doce idiomas están completos: interfaz, instalador, pantalla de entrada, nombres de los programas y errores habituales. Son traducciones automáticas sin revisar por hablantes nativos, y Configuración lo dice. En hebreo, las ventanas se leen de derecha a izquierda.
- Arranque seguro (Secure Boot) en el sistema instalado, en Configuración › Firmware: se crean claves propias del equipo, se guardan en la placa junto a las de Microsoft y cada actualización se firma sola. Funciona con Limine, systemd-boot y GRUB.
- Si parte del arranque queda sin firmar, se avisa antes de reiniciar, y se arregla con «Firmar otra vez».
- Al volver a una copia del sistema, un corte de luz en cualquier momento ya no deja el equipo sin arrancar solo.
- Lector de pantalla, en Accesibilidad: Orca se instala al pedirlo y se enciende también con Ctrl+Super+Intro. Los botones, campos, interruptores y listas dicen su nombre y su estado, en las ventanas y en los paneles.
- Filtro de color para toda la pantalla, en Accesibilidad: verde, rojo o azul débil, y grises.
- Teclas especiales: Mayús, Ctrl y Alt esperan a la tecla siguiente sin mantenerlas pulsadas.
- Si la interfaz se cierra con la sesión bloqueada, vuelve sola y sigue pidiendo la contraseña. Antes había que apagar el equipo.
- El primer clic en una ventana o un panel recién abiertos ya no se pierde.
- El menú de inicio de Waffle se abre siempre con Super, aunque se pulse mientras se está cerrando.
- Al recorrer una lista desplegable con el teclado se ve la opción en la que se está.
- Las barras de las dos familias dicen qué programa usa el micrófono, la cámara o la pantalla compartida, y el aviso se quita solo al terminar.
- Mientras grabas la pantalla, la barra enseña el tiempo y se detiene con un clic. «Grabación guardada» sale cuando el vídeo ya está completo, y si la grabación se interrumpe, se avisa.
- La grabación de pantalla puede incluir el micrófono, solo o junto con el sonido del equipo. Viene apagado; se enciende al elegir la zona, en el panel de Super+G o en Configuración, Servicios.
- El aviso de contraseña de Waffle dice si era incorrecta, deja elegir otro administrador y no admite pulsar «Sí» mientras comprueba.
- Las páginas de Personalización tienen el mismo aspecto que las del sistema y se manejan enteras con el teclado. «Interfaz» pasa a llamarse «Paneles y bloqueo», «Avanzado» reúne lo que casi nadie cambia y el buscador encuentra cada opción.
- Activar o desactivar la ubicación para el clima se nota al momento; antes había que reiniciar la interfaz.
- Suspender y luego hibernar, en Energía, si se ha permitido hibernar: tras el tiempo que elijas, o con poca batería, se guarda todo y el equipo se apaga. Vale también al cerrar la tapa. Si después no se podría volver, como con el núcleo recién actualizado, el equipo solo se suspende.
- «Abrir con la tarjeta NVIDIA» en los equipos con dos tarjetas, en el lanzador, en los menús de Waffle y en Programas. Se puede recordar para cada programa.
- El Wi-Fi usa los canales y la potencia del país de la zona horaria, al instalar y al cambiarla.
- El cambio a HDR en pantalla completa se elige en Pantallas. Viene apagado, porque algunas pantallas HDMI se quedan en negro.
- Impresoras antiguas, en Impresoras: se busca su controlador entre los libres, que se instalan al pedirlo.
- En hebreo se reflejan también la barra, los paneles, los menús, los avisos y sus atajos, con las dos familias. Los relojes, los controles de la música, el código y los escritorios siguen de izquierda a derecha.
- El selector de fondos ya no corta el nombre de las carpetas en los idiomas de palabras largas.
- Las actualizaciones de Arch ya no quitan los arreglos que Liminal OS añade a su escritorio y a la pantalla de entrada.
- Si el servidor de Liminal OS falla o envía algo que no es de fiar, el resto del sistema se actualiza igual, también cuando a la vez falla uno de los servidores de Arch.
- La imagen llevará, además de su suma, una firma que dice quién la hizo. La guía explica cómo comprobarla.
- Al instalar solo Umbra sobre Arch no se descarga lo que es de Liminal OS ni los controladores de NVIDIA.
- **Comprobar este equipo:** página nueva en Configuración, también desde la bienvenida, que mira tarjetas gráficas, red, sonido, cámara, disco y lo demás, prueba a suspender dos veces y a hibernar, y pregunta lo que solo puede ver una persona. Se puede parar y sigue tras un reinicio.
- El resultado de esa comprobación se lee antes de guardarlo, no lleva datos personales y no se envía a ningún sitio.
- El informe de errores oculta también los números de serie de discos NVMe y los nombres de carpetas personales que aparecen en los servicios.
- La interfaz gasta mucha menos memoria en reposo, sobre todo en equipos sin tarjeta gráfica y en máquinas virtuales: unos 210 MB menos, medidos en una.
- **Lector en la pantalla de entrada:** con Ctrl+Super+Intro o con su botón, una voz dice el usuario, los botones, los menús y los errores, para poder entrar sin ver la pantalla. No dice lo que se escribe en la contraseña y sigue encendido la próxima vez.
- Una ventana que se abre con la pantalla bloqueada aparece al desbloquear, en el espacio de trabajo que se veía. Antes se quedaba en uno oculto. Con varias pantallas, se vuelve a la que estaba en uso.
- Suspender y luego hibernar: si el reloj del equipo lo despierta un instante antes de tiempo, hiberna igualmente en vez de quedarse encendido.
- El instalador puede activar el arranque seguro sin depender de Microsoft: con la placa en «Setup Mode», crea las claves del equipo, firma Liminal OS y las guarda en la placa. Si algo falla, el sistema queda instalado y arranca con Secure Boot desactivado.
- Al reparar un sistema firmado desde el USB, los núcleos rehechos se firman, y una placa que guarda solo parte de las claves ya no se da por buena.
- Con GRUB y el disco cifrado, tardar más de minuto y medio en escribir la contraseña ya no deja el arranque en modo de emergencia.
- Con «Bloquear con Hyprlock», Super+L ya no abre dos Hyprlock ni deja uno abierto después de desbloquear, y su fecha pone el día delante del mes.
- La barra, el buscador y otras ventanas ya no se abren de vez en cuando con campos más altos y la etiqueta encima: Qt elegía otro estilo según qué archivo cargaba primero.
- En Liminal Browser se puede escribir con formato en editores de correo, foros y notas: negrita, listas, enlaces, deshacer y pegar sin restos de otra web.
- Liminal Browser tiene controles propios para fechas, horas, colores y deslizadores, con ratón y con teclado.
- Las animaciones que las webs hacen con programas se ven en Liminal Browser.
- Más webs se ven completas en Liminal Browser: hojas de estilo adelantadas, iconos guardados aparte, foros Discourse y tablas con cabeceras fijas.
- Lo que se copia de una web en Liminal Browser conserva negritas, enlaces, listas y tablas al pegarlo en un documento o un correo.
- Liminal Browser corta los renglones y parte las palabras según el idioma del texto.
- En Liminal Browser el puntero cambia al pasar sobre un enlace aunque lo que se mueva sea la página, y lo que una web marca como no copiable, como los números de línea, ya no se copia. Pulsar en lo vacío de una página corta quita lo que estaba elegido.
- «Reparar un sistema», en el USB de instalación: si tu Liminal OS no arranca, dice qué le pasa y lo arregla con unos clics, también con el disco cifrado, después de cambiar la placa o volviendo a una copia anterior. No formatea nada ni toca tus archivos.
- Si una instalación o una reparación falla, el registro se guarda en una memoria USB con un botón, sin tu nombre, contraseñas ni direcciones. Antes se perdía al apagar el equipo.
- El traductor de pantalla funciona sin clave ni cuenta de Google Cloud. La imagen se lee en tu equipo y no sale de él; solo se envía el texto, al mismo servicio que el traductor del panel, y la primera vez lo explica y pide permiso. Lee inglés de fábrica y otros 24 idiomas se instalan desde ahí.
- Abrir y guardar en Firefox y en la mayoría de los programas usa una ventana propia, con vista previa, recientes, búsqueda y todo el teclado. El programa solo recibe lo que eliges. Si esa ventana fallara, sale la de KDE.
- En Archivos, el tabulador llega también a la lista, el lector de pantalla dice cada archivo y al abrir una ruta la lista baja hasta él.
- Un disco de red que deja de responder ya no impide que se abra Archivos.
- Si eliges para Umbra un idioma distinto del que tiene el sistema, las fechas, los días y el primer día de la semana salen también en él. Antes seguían en el del sistema.
- En hebreo, Archivos y la ventana de abrir y guardar ponen los archivos, las columnas y los menús de derecha a izquierda, y el traductor de pantalla escribe cada idioma desde su lado.
- En hebreo, la pantalla de entrada va de derecha a izquierda.
- El reloj del escritorio va al lugar que eliges en Configuración. Antes iba al de la opción anterior.
- El calendario de Waffle respeta el primer día de la semana que hayas elegido.

## 0.2.1: seguridad (23 de diciembre de 2026)

Actualiza cuanto antes: la 0.2.0 y las anteriores tienen estos fallos. Algunos venían del proyecto original.

- Se han corregido varios fallos que permitían ejecutar órdenes en tu cuenta con datos manipulados por otra persona.
- La IA de la barra lateral enseña entera cada orden antes de que la apruebes, y pide permiso para leer o cambiar los ajustes. No puede tocar las opciones que ejecutan órdenes.
- Los textos que llegan de fuera, como avisos y títulos, se muestran tal cual: no cargan imágenes de internet ni abren programas.
- Las capturas temporales y las órdenes de la IA se guardan en una carpeta privada de la sesión.
- Las direcciones que copias ya no se envían a Google para mostrar su icono en el historial.
- La sesión se bloquea aunque la interfaz no responda, y la pantalla de bloqueo tapa las ventanas desde el primer momento.

Queda para la próxima versión: al cambiar la contraseña de una red Wi-Fi guardada, otra cuenta abierta en el mismo equipo podría verla durante un instante.

## 0.2.0: revisión de `liminal` (22 de diciembre de 2026)

### Corregido

- **Fondos dañados:** una imagen o un vídeo que no se puede leer se rechaza antes de cambiar nada. Antes quedaba guardado y el escritorio se quedaba sin fondo.
- **Vídeos con la extensión en mayúsculas** (`.MP4`): se tomaban por imágenes. Además se admiten como fondo `m4v`, `ogv`, `wmv`, `flv`, `mpg` y `mpeg`.
- **Programas que no responden:** «Limpiar GPU» y otras órdenes se quedaban esperando para siempre a `nvidia-smi`, `ffmpeg` o `hyprctl`. Ahora tienen un límite de tiempo.
- **Traducir la interfaz con IA** ya no modifica `en_US.json`, que es un archivo instalado: tras hacerlo, `liminal update` dejaba de actualizarlo.
- **Opciones mal escritas:** muchas órdenes las ignoraban y actuaban igual. Ahora todas las rechazan y salen con el código 2.
- `liminal launch` indica el error si no hay ningún programa disponible, y `record` rechaza `--region` junto con `--fullscreen`.

### Cambiado

- Todas las órdenes tienen `--help`, admiten `--opción=valor` y muestran los errores del mismo modo.
- Si una orden lanzada desde un atajo o un botón falla, el error aparece en una notificación.
- La pantalla de bloqueo consulta Bloq Mayús directamente a Hyprland, sin abrir otro programa cuatro veces por segundo.
- `liminal gcloud token` ya no admite la clave como argumento, porque la podían ver otros usuarios del equipo. Se pasa en `SERVICE_KEY_CONTENT` o por la entrada estándar.
- `liminal doctor` comprueba los programas que necesita cada orden.
- El código se reparte en módulos por tema, con una tabla de órdenes. `rust/README.md` explica cómo añadir una, y GitHub comprueba el formato, las pruebas y las bibliotecas.

## 0.1.0: Rust y paquetes propios (22 de diciembre de 2026)

### Cambiado

- **Un solo programa, `liminal`,** escrito en Rust, sustituye a los scripts de Python y Bash de la interfaz, de Hyprland y de hyprlock, y al instalador. El código está en `rust/`.
- **Sin entorno de Python.** Desaparecen `~/.local/state/quickshell/.venv` y sus 33 bibliotecas; si vienes de una versión anterior, `liminal install` borra ese entorno.
- **Sin AUR.** Los paquetes que Arch no tiene en sus repositorios se preparan con los PKGBUILD de `packages/` y se descargan de las publicaciones de este repositorio. `install.sh` comprueba su SHA-256.
- Un paquete, `liminal`, sustituye a los metapaquetes `illogical-impulse-*`.
- La instalación muestra un resumen de los cambios y pregunta dos veces, una por los archivos y otra por el sistema, en lugar de confirmar orden por orden.
- La copia de seguridad ya no es una pregunta: se hace siempre, salvo con `--skip-backup`.
- `mpvpaper`, para los fondos de vídeo, se instala con el resto.
- `plasma-browser-integration` pasa a ser opcional y no se instala.
- `gnome-desktop-4` deja de ser necesario: las miniaturas las genera `liminal`.

### Añadido

- `liminal update`, que aplica la versión nueva sin tocar los archivos que hayas modificado.
- `liminal uninstall`, que solo borra archivos instalados sin modificar y puede recuperar la copia de seguridad.
- `liminal doctor`, un diagnóstico para adjuntar al informar de un fallo.
- `--dry-run`, para ver los cambios sin hacerlos.

### Eliminado

- `./setup`, `./diagnose` y `sdata/`, con los archivos para Fedora, Gentoo y Nix.
- Las opciones `--skip-sysupdate`, `--skip-plasmaintg`, `--skip-alldeps`, `--skip-allgreeting`, `--clean`, `--exp-files`, `--via-nix` e `--ignore-outdate`, y las órdenes `exp-update` y `exp-merge`.

## Primera publicación (22 de diciembre de 2026)

Algunos puntos describen el instalador anterior, que la 0.1.0 sustituye.

### Corregido

- **hyprlock (pantalla de bloqueo de respaldo):** el instalador copia `hyprlock/check-capslock.sh`, `hyprlock/status.sh` y `hyprlock/colors.conf`, que `hyprlock.conf` necesita. Si ya existe `colors.conf`, se conserva.
- **Notificaciones en un monitor concreto:** la configuración declaraba `notifications.monitor`, pero la interfaz leía `notifications.forceMonitor`. Ahora se declara `forceMonitor`.
- **Barra:** se quita un `padding` que dependía de `widgetPadding`, una propiedad que no existe.
- **Dependencias que faltaban en Arch:** `gnome-desktop-4`, que usa el generador de miniaturas, y `plasma-systemmonitor`, el administrador de tareas predeterminado.

- **Instalador sin terminal:** si una orden falla y no se puede preguntar qué hacer, el instalador termina en lugar de repetirla sin fin.
- **Google Sans Flex:** la descarga usa `git fetch` y `git reset`, de modo que se puede repetir sobre una copia anterior.

### Añadido

- Servicio `GpuUsage`, que lee los datos de `nvidia-smi`, e indicador de VRAM en la barra horizontal.
- Datos de la GPU en la ventana emergente de recursos: VRAM, carga, temperatura, consumo, reloj y ventilador.
- Botón «Limpiar GPU» (`bar.utilButtons.showGpuClean`), desactivado de fábrica, con su interruptor en Ajustes y el script `scripts/gpu/clean-gpu.sh`. Solo cierra programas de IA conocidos.
- Traducción de los textos nuevos en `es_MX.json`. En automático, cualquier configuración regional en español (`es_ES`, `es_PE`…) carga esa traducción.
- `install.sh`, que descarga o actualiza el repositorio y ejecuta el instalador. La orden de instalación funciona en bash, zsh y fish.
- En `hypr/custom/general.lua`: `cm_auto_hdr = 0`, `send_content_type = false`, `render_unfocused_fps = 30` y `not_shown_fifo_lock = 1`.
- En `hypr/custom/rules.lua`: `render_unfocused` para ventanas de clase `steam_app*` y `gamescope`.

Los archivos de `hypr/custom` solo se copian si esa carpeta no existe.

### Cambiado

- **Quickshell** se instala desde `extra` (`quickshell>=0.3.2`). El metapaquete pasa de `illogical-impulse-quickshell-git` a `illogical-impulse-quickshell`.
- `adw-gtk-theme` y `ttf-material-symbols-variable` sustituyen a sus variantes `-git`. El instalador retira los paquetes antiguos.
- Las dependencias de todos los metapaquetes se instalan en una sola transacción de `yay`.
- Al retirar paquetes obsoletos, solo se intenta con los que están instalados.
- MicroTeX se compila en paralelo.
- La fuente Google Sans Flex se descarga sin su historial de Git.
- Nuevo fondo de pantalla predeterminado, `liminal_wallpaper.jpg`, generado por código para este proyecto (GPL-3.0).
- Los textos de presentación del instalador indican el nombre del proyecto y su origen, y la ventana de ajustes lleva el nombre del proyecto.

### Eliminado

- El fondo `default_wallpaper.png`.
- El README, las plantillas y los flujos de GitHub propios del repositorio original.
