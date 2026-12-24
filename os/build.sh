#!/usr/bin/env bash
# Construye la ISO de Liminal OS. En Arch, como root y con archiso (mejor en una máquina virtual).
# Uso: os/build.sh <carpeta con los paquetes propios> <carpeta de salida>
# Aquí no se firma: esta máquina no debe tener la clave. Copia la imagen y su .sha256 al equipo que la tiene y usa
# «packages/build.sh --iso».
set -euo pipefail
(( EUID == 0 )) || { echo "ejecútalo como root" >&2; exit 1; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(realpath "$1"); out=$(realpath -m "$2")
work=$(mktemp -d /var/tmp/liminal-os.XXXX); trap 'rm -rf "$work"' EXIT

mkdir "$work"/{repo,profile}
cp "$repo"/*.pkg.tar.zst "$work/repo/"
( cd "$work/repo"; repo-add -q liminal.db.tar.gz ./*.pkg.tar.zst )
cp -r "$here"/{airootfs,grub,syslinux,packages.x86_64,pacman.conf,profiledef.sh} "$work/profile/"
# Con él, el sistema instalado recibe también las versiones nuevas de los paquetes propios.
if compgen -G "$repo/liminal-keyring-*.pkg.tar.zst" >/dev/null; then echo liminal-keyring >> "$work/profile/packages.x86_64"; fi
# El menú del USB se ve como el del sistema instalado.
bsdtar -xf "$repo"/liminal-os-[0-9]*.pkg.tar.zst -C "$work/profile/grub" --strip-components 3 usr/share/grub/themes
sed -i "s#@REPO@#$work/repo#" "$work/profile/pacman.conf"
mkarchiso -v -w "$work/w" -o "$out" "$work/profile"
( cd "$out"; for f in liminal-os-*.iso; do sha256sum "$f" > "$f.sha256"; done )
