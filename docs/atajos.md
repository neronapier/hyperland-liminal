# Atajos de teclado

Lista extraída de `dots/.config/hypr/hyprland/keybinds.lua`. En el escritorio, `Super+F1` muestra los atajos que tienen descripción.

`Super` es la tecla Windows. Para añadir o cambiar atajos, consulta [Personalización](personalizacion.md#atajos-propios).

## Interfaz

| Atajo | Acción |
|:--|:--|
| `Super` (pulsar y soltar) | Buscador |
| `Super+Tab` | Vista general de espacios de trabajo |
| `Super+A`, `Super+B` o `Super+O` | Panel izquierdo |
| `Super+Alt+A` | Separar o acoplar el panel izquierdo |
| `Super+N` | Panel derecho |
| `Super+F1`, `Super+/` | Lista de atajos |
| `Super+K` | Teclado en pantalla |
| `Super+M` | Controles multimedia |
| `Super+G` | Capa de widgets |
| `Super+J` | Mostrar u ocultar la barra |
| `Super+I` | Ajustes |
| `Ctrl+Alt+Supr` | Menú de sesión |
| `Ctrl+Super+T` | Elegir fondo de pantalla |
| `Ctrl+Super+Alt+T` | Fondo aleatorio de la carpeta actual |
| `Ctrl+Super+Shift+D` | Modo claro u oscuro |
| `Ctrl+Super+P` | Cambiar de familia de paneles (`ii` o `waffle`) |
| `Ctrl+Super+R` | Reiniciar los widgets |
| `Super+Shift+F1` | Ventana de bienvenida |

## Aplicaciones

Cada atajo abre el primer programa instalado de una lista definida en `hyprland/variables.lua`.

| Atajo | Acción |
|:--|:--|
| `Super+Enter`, `Super+T` o `Ctrl+Alt+T` | Terminal |
| `Super+E` | Gestor de archivos |
| `Super+W` | Navegador |
| `Super+C` | Editor de código |
| `Super+X` | Editor de texto |
| `Ctrl+Super+V` | Mezclador de volumen |
| `Ctrl+Shift+Esc` | Administrador de tareas |
| `Ctrl+Super+Shift+Alt+W` | Ofimática |

## Capturas y utilidades

| Atajo | Acción |
|:--|:--|
| `Super+V` | Historial del portapapeles |
| `Super+.` | Emojis |
| `Super+Shift+S` | Capturar una región |
| `Impr Pant` | Copiar el monitor activo al portapapeles |
| `Ctrl+Impr Pant` | Lo mismo, y guardarlo en `Screenshots`, dentro de tu carpeta de imágenes |
| `Super+Shift+X` | Reconocer texto de una región y copiarlo |
| `Super+Shift+T` | Traducir el contenido de la pantalla |
| `Super+Shift+A` | Buscar una región en Google Lens ([la sube a uguu.se](arquitectura.md#búsqueda-por-imagen)) |
| `Super+Shift+C` | Copiar un color de la pantalla |
| `Super+Shift+R` o `Super+Alt+R` | Grabar una región, sin sonido |
| `Ctrl+Alt+R` | Grabar la pantalla, sin sonido |
| `Super+Shift+Alt+R` | Grabar la pantalla, con sonido |
| `Super+Shift+Alt+clic derecho` | Resumir el texto seleccionado con IA (requiere Ollama con un modelo en marcha) |
| `Super+-` y `Super+=` | Reducir y ampliar el zoom; también con `-` y `+` del teclado numérico |

## Ventanas

| Atajo | Acción |
|:--|:--|
| `Super+flechas` | Mover el foco |
| `Super+[` y `Super+]` | Mover el foco a la izquierda y a la derecha |
| `Super+Shift+flechas` | Mover la ventana |
| `Super+arrastrar con el botón izquierdo o central` | Mover la ventana |
| `Super+arrastrar con el botón derecho` | Cambiar el tamaño |
| `Super+Q` | Cerrar |
| `Super+Shift+Alt+Q` | Forzar el cierre de la ventana que elijas |
| `Super+Alt+Espacio` | Alternar entre flotante y mosaico |
| `Super+D` | Maximizar |
| `Super+F` | Pantalla completa |
| `Super+Alt+F` | Hacer creer a la aplicación que está a pantalla completa |
| `Super+P` | Fijar la ventana |
| `Super+;` y `Super+'` | Ajustar la proporción de la división |
| `Ctrl+Super+\` | Cambiar el tamaño a 640 × 480 |

`Alt+F4` no cierra la ventana desde Hyprland: muestra un aviso y deja pasar la pulsación a la aplicación.

## Espacios de trabajo

Los números actúan dentro del grupo de diez espacios en el que estás: en el espacio 13, `Super+2` lleva al 12.

| Atajo | Acción |
|:--|:--|
| `Super+1` … `Super+0` | Ir al espacio 1 a 10 del grupo; también con el teclado numérico |
| `Super+Alt+1` … `Super+Alt+0` | Enviar la ventana a ese espacio sin seguirla; también con el teclado numérico |
| `Ctrl+Super+←` y `→` | Espacio anterior y siguiente |
| `Super+Re Pág` y `Av Pág` | Espacio anterior y siguiente |
| `Super+rueda` | Cambiar de espacio |
| `Ctrl+Super+[` y `]` | Espacio anterior y siguiente |
| `Ctrl+Super+Alt+←` y `→` | Anterior y siguiente entre los espacios abiertos del monitor |
| `Ctrl+Super+↑` y `↓` | Retroceder y avanzar cinco espacios |
| `Super+Shift+Re Pág` y `Av Pág` | Enviar la ventana al espacio anterior o siguiente; también con `Super+Alt` |
| `Ctrl+Super+Shift+←` y `→` | Enviar la ventana al espacio anterior o siguiente |
| `Super+Shift+rueda` o `Super+Alt+rueda` | Enviar la ventana a un espacio contiguo |
| `Super+S`, `Ctrl+Super+S` o `Super+botón lateral` (`mouse:275`) | Mostrar u ocultar el espacio especial |
| `Super+Alt+S` | Enviar la ventana al espacio especial |

## Multimedia y brillo

| Atajo | Acción |
|:--|:--|
| `Super+Shift+P` | Reproducir o pausar |
| `Super+Shift+N` | Pista siguiente |
| `Super+Shift+B` | Pista anterior |
| `Super+Shift+M` | Silenciar el sonido |
| `Super+Alt+M` o `Alt+tecla de silencio` | Silenciar el micrófono |
| `Super+Shift+Alt+botones laterales` | Pista anterior (`mouse:275`) y siguiente (`mouse:276`) |

Las teclas multimedia, de volumen, de silencio y de brillo también funcionan. El volumen cambia de 2 en 2 % y no sube del 150 %.

## Sesión

| Atajo | Acción |
|:--|:--|
| `Super+L` | Bloquear |
| `Super+Shift+L` | Suspender |
| `Ctrl+Shift+Alt+Super+Supr` | **Apagar el equipo**, sin confirmación |

## Máquinas virtuales

`Super+Alt+F1` desactiva los demás atajos para que lleguen a la máquina virtual. Púlsalo otra vez para recuperarlos.

## Pruebas

`Super+Alt+F11`, `Super+Alt+F12` y `Super+Alt+=` envían notificaciones de prueba heredadas del original.
