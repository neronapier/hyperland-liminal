# Licencias

Umbra es una versión modificada de [end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) y se distribuye bajo la GPL-3.0. El texto completo está en [`LICENSE`](../LICENSE). Los cambios se hacen desde el 22 de diciembre de 2026 y se describen en [`CHANGELOG.md`](../CHANGELOG.md).

El repositorio contiene código de otros proyectos. Los avisos que incluye cada archivo se conservan:

| Código | Origen | Licencia |
|:--|:--|:--|
| `dots/.config/quickshell/ii/modules/common/widgets/shapes/` | [end-4/rounded-polygon-qmljs](https://github.com/end-4/rounded-polygon-qmljs) | Apache-2.0, texto en [`LICENSE`](../dots/.config/quickshell/ii/modules/common/widgets/shapes/LICENSE) de esa carpeta |
| `dots/.config/quickshell/ii/modules/common/functions/fuzzysort.js` | [farzher/fuzzysort](https://github.com/farzher/fuzzysort), © 2018 Stephen Kamenar | MIT, [`MIT.txt`](MIT.txt) |
| `dots/.config/quickshell/ii/modules/common/functions/levendist.js` | [koeqaife/hyprland-material-you](https://github.com/koeqaife/hyprland-material-you) | GPLv3 |
| `DirectoryIcon.qml` y `Brightness.qml` | [caelestia-dots/shell](https://github.com/caelestia-dots/shell) | GPLv3 |
| Iconos «start-here», «search» y «task view» de `dots/.config/quickshell/ii/assets/icons/fluent/` | [Windows 11, de Joshua Oghenekaro Okwe](https://www.figma.com/community/file/1123040825921884189/windows-11), con cambios | CC BY 4.0, según el [`README.md`](../dots/.config/quickshell/ii/assets/icons/fluent/README.md) de esa carpeta |
| `dots/.config/matugen/templates/ags/sourceviewtheme*.xml` | © 2014 Leo Iannacone | GNU Library GPL 2 o posterior, según el aviso del archivo |
| `dots/.config/quickshell/ii/services/MprisController.qml` | [outfoxxed/nixnew](https://git.outfoxxed.me/outfoxxed/nixnew) | Sin licencia; según el aviso del archivo, el autor permite redistribuirlo |
| `dots/.config/quickshell/ii/assets/emojis-es.txt` | Nombres de los emojis en español de [Unicode CLDR](https://github.com/unicode-org/cldr-json) | Unicode License V3, [`Unicode.txt`](Unicode.txt) |
| `dots/.config/quickshell/ii/modules/instalador/world.json` | Contornos de los países de [Natural Earth](https://www.naturalearthdata.com/) 1:50m, simplificados con mapshaper y convertidos a trazos SVG | Dominio público |

`LGPL-3.0.txt` procede del repositorio original y se conserva.

## Código portado a Rust

Partes de `liminal` son traducciones a Rust de otros proyectos. Los avisos completos están en [`codigo-portado.txt`](codigo-portado.txt).

| Código | Origen | Licencia |
|:--|:--|:--|
| `rust/src/graphics/regions.rs` | Búsqueda selectiva de [opencv_contrib](https://github.com/opencv/opencv_contrib) (`ximgproc`) | Apache-2.0 el repositorio; BSD de 3 cláusulas en el aviso de los dos archivos portados |
| `rust/src/graphics/quantize.rs` | [Material Color Utilities](https://github.com/material-foundation/material-color-utilities), © Google LLC, a través de materialyoucolor | Apache-2.0 y MIT |
| `rust/src/graphics/m3.rs` | [materialyoucolor-python](https://github.com/T-Dynamos/materialyoucolor-python) 2.0.10, © 2023 Ansh Dadwal, derivado de Material Color Utilities | MIT y Apache-2.0 |
| `rust/src/commands/kde.rs` y `rust/assets/kde/` | [kde-material-you-colors](https://github.com/luisbocanegra/kde-material-you-colors) 1.10.1, de Luis Bocanegra | GPL-3.0; los dos `.theme`, MIT |
| `rust/src/commands/thumbnails.rs` | [thumbnail-generator-ubuntu](https://github.com/difference-engine/thumbnail-generator-ubuntu), © 2019 Functional Paradigms Pvt Ltd | MIT |
| `rust/src/commands/ai.rs` (`loaded-models`) | [LLM_Scripts](https://github.com/strikeoncmputrz/LLM_Scripts) | Apache-2.0 |

`rust/src/graphics/image_ops.rs` reproduce los resultados numéricos de algunas operaciones de Pillow y OpenCV para que los colores no cambien. No contiene código copiado de Pillow.

## Bibliotecas de Rust

`liminal`, `liminal-setup` y `liminal-browser` llevan dentro bibliotecas de crates.io. Cada paquete instala en `/usr/share/licenses/<paquete>/rust-crates.txt` la lista, la licencia de cada una y los textos. El archivo lo escribe [`packages/avisos.rs`](../packages/avisos.rs) al compilar, con las versiones de ese `Cargo.lock`. Si una biblioteca no trae su licencia, el paquete no se compila hasta resolverlo.

El navegador incluye además, con sus avisos en `datos.txt`:

| Datos | Origen | Licencia |
|:--|:--|:--|
| `browser/crates/text/data/hyphens-es.txt` | [hyph-utf8](https://www.hyphenation.org/tex), © Javier Bezos y CervanTeX | MIT |
| `browser/crates/text/data/hyphens-en.txt` | [hyph-utf8](https://www.hyphenation.org/tex), © 1990, 2004, 2005 Gerard D.C. Kuiken | Libre, si se conserva su aviso |
| `browser/crates/js/src/emoji.txt` | Unicode 17.0 | Unicode License V3 |
| Lista de dominios públicos, en la biblioteca `psl` | [publicsuffix.org](https://publicsuffix.org) | MPL-2.0 |

El menú de arranque de `liminal-os` usa las letras Adwaita Sans y Adwaita Mono, convertidas al formato de GRUB: OFL-1.1, [`OFL-adwaita.txt`](OFL-adwaita.txt).

## Paquetes que redistribuimos

Las publicaciones incluyen estos programas, fuentes y temas de otros autores. Cada paquete instala su licencia en `/usr/share/licenses/<paquete>`, y su PKGBUILD, en [`packages/`](../packages), indica el origen exacto y la suma SHA-256 de lo que descarga.

| Paquete | Origen | Licencia | Qué hacemos |
|:--|:--|:--|:--|
| `bibata-modern-classic` | [ful1e5/Bibata_Cursor](https://github.com/ful1e5/Bibata_Cursor) | GPL-3.0 | Empaquetar el cursor que publica el autor. Los dibujos de los que sale van en el `.src.tar.gz` |
| `breeze-plus` | [mjkim0727/breeze-plus](https://github.com/mjkim0727/breeze-plus) | LGPL-2.1 | Empaquetar |
| `darkly` | [Bali10050/Darkly](https://github.com/Bali10050/Darkly) | GPL-2.0 o posterior | Compilar |
| `microtex` | [end-4/MicroTeX](https://github.com/end-4/MicroTeX) | MIT; sus fuentes, OFL-1.1, GPL-3.0 o posterior y licencias propias de Knuth y dsrom | Compilar, con el parche `headless.patch` |
| `mpvpaper` | [GhostNaN/mpvpaper](https://github.com/GhostNaN/mpvpaper) | GPL-3.0 o posterior | Compilar |
| `nvidia-580xx-utils`, `lib32-nvidia-580xx-utils` y `nvidia-580xx-dkms` | [NVIDIA](https://www.nvidia.com/en-us/drivers/unix/), con la receta de AUR y tres parches | La de NVIDIA, que no es libre. `nvidia-modprobe`, GPL-2.0: [su código](https://github.com/NVIDIA/nvidia-modprobe) | Empaquetar los binarios sin tocarlos y cambiar cuatro archivos de código del módulo, que lo dicen en su primera línea. [Condiciones](../docs/repositorio.md#el-controlador-580-de-nvidia) |
| `quickshell` | [quickshell](https://git.outfoxxed.me/quickshell/quickshell), con cambios: `closed-window-capture.patch` y los ajustes de memoria de jemalloc que añade el PKGBUILD | LGPL-3.0 | Compilar con el Qt actual, sin su ventana de fallos |
| `sddm` | [sddm](https://github.com/sddm/sddm), con la receta de Arch, cuatro correcciones de su repositorio y `sesion-cortada.patch` | GPL-2.0 o posterior | Compilar |
| `otf-space-grotesk` | [floriankarsten/space-grotesk](https://github.com/floriankarsten/space-grotesk) | OFL-1.1 | Empaquetar |
| `ttf-google-sans-flex` | [end-4/google-sans-flex](https://github.com/end-4/google-sans-flex) | OFL-1.1 | Empaquetar |
| `ttf-readex-pro` | [ThomasJockin/readexpro](https://github.com/ThomasJockin/readexpro) | OFL-1.1, con nombre reservado | Empaquetar |
| `ttf-twemoji` | [jdecked/twemoji](https://github.com/jdecked/twemoji), compilada por [JoeBlakeB](https://github.com/JoeBlakeB/ttf-twemoji-aur) | Apache-2.0 y CC BY 4.0 | Empaquetar |
| `wlogout` | [ArtsyMacaw/wlogout](https://github.com/ArtsyMacaw/wlogout) | MIT | Compilar |

Varios PKGBUILD parten de los de AUR, como indica su primera línea. El código fuente de `bibata-modern-classic`, `breeze-plus`, `darkly`, `microtex`, `mpvpaper`, `quickshell` y `sddm` se publica junto a los paquetes, en archivos `.src.tar.gz` que incluyen los parches; el de `liminal`, `liminal-os`, `liminal-setup` y `liminal-browser` es este repositorio, en la etiqueta de cada versión.

Los demás programas se instalan desde los repositorios de Arch y no forman parte de este proyecto.
