# Marca de Liminal OS y de Umbra

Los SVG son los originales. `-symbolic`: una tinta, para la barra y los menús; `-app`: con fondo, para lanzadores y ventanas.
Este programa dibuja lo demás; el resultado se guarda en el repositorio, así que solo hace falta al cambiar la marca:

```sh
cargo run --release -- fondos <carpeta>                # los fondos, a 3840×2160 → dots/.config/quickshell/ii/assets/images
cargo run --release -- inicio <esa carpeta> <imagen>   # el fondo desenfocado de la pantalla de inicio de sesión
cargo run --release -- arranque <carpeta>              # plymouth, GRUB, Limine y syslinux
```

`arranque` deja en `frases/` lo que dice la petición de la contraseña del disco: `en` va con el tema de plymouth y `es`, en
`raiz/usr/share/liminal-os/arranque/es`, de donde pasa al arranque si el sistema está en español.

Las letras del menú de GRUB (Adwaita, OFL-1.1), con R = `0x20-0x17f,0x2010-0x2026,0x20ac-0x20ac,0x2190-0x2193,0x2500-0x259f`:

```sh
grub-mkfont -r R -s 24 -n Liminal -o liminal.pf2 AdwaitaSans-Regular.ttf
grub-mkfont -r R -s 16 -n "Liminal Mono" -o liminal-mono.pf2 AdwaitaMono-Regular.ttf
```

Colores: noche `#14151f`, luz `#ffb98a` y `#f0935a`, penumbra `#7d6f9e` y `#6d6a9c`.
