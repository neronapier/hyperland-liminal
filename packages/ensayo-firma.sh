#!/usr/bin/env bash
# Ensaya, con claves de usar y tirar, todo lo que se hará con la de verdad: crearla, firmar, que un byte cambiado falle, un robo y
# la caducidad. Usa clave.sh, build.sh y el PKGBUILD de liminal-keyring tal como están, y el pacman del sistema.
#   sudo packages/ensayo-firma.sh --maquina-de-pruebas
# Solo en una máquina virtual que se pueda tirar: cambia la hora, las claves de pacman y /etc/pacman.conf.
# Necesita base-devel. Tarda unos dos minutos.
set -euo pipefail
export LC_ALL=C

die() { echo "Error: $*" >&2; exit 1; }
(( EUID == 0 )) || die "ejecútalo como root"
systemd-detect-virt -q --vm || die "esto no es una máquina virtual"
[[ ${1:-} == --maquina-de-pruebas ]] || die "cambia la hora y las claves del sistema. Si esta máquina se puede tirar, añade --maquina-de-pruebas"

src=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
user=ensayo-firma
base=/var/tmp/ensayo-firma
server=/srv/liminal
conf=$base/pacman.conf
usb_pass='memorias de usar y tirar' day_pass='diaria de usar y tirar' new_pass='diaria nueva de tirar'
start=$(date +%s) up=$(cut -d. -f1 /proc/uptime)
count=0

cleanup() {
  umount "$base"/usb? 2>/dev/null || true
  date -s "@$((start + $(cut -d. -f1 /proc/uptime) - up))" >/dev/null
  timedatectl set-ntp true 2>/dev/null || true
}
trap cleanup EXIT

title() { printf '\n== %s\n' "$*"; }
ok() { count=$((count + 1)); echo "  bien: $*"; }
# must <qué> <orden...>: tiene que salir bien.   cannot <qué> <orden...>: tiene que fallar.
must() { local what=$1; shift; "$@" >"$base/salida" 2>&1 || { tail -20 "$base/salida"; die "tenía que funcionar: $what"; }; ok "$what"; }
cannot() { local what=$1; shift; ! "$@" >"$base/salida" 2>&1 || { tail -20 "$base/salida"; die "tenía que fallar: $what"; }; ok "$what ($(grep -iE 'error|BAD' "$base/salida" | head -1 | cut -c1-120))"; }
said() { grep -qF -- "$1" "$base/salida" || { cat "$base/salida"; die "se esperaba «$1»"; }; }

as_user() { runuser -u "$user" -- env -C "$home" HOME="$home" GNUPGHOME="$home/.gnupg" "$@"; }
# La contraseña de cada día la escribiría el usuario en una ventana: aquí la da el agente de gpg.
unlock() {
  as_user gpgconf --kill gpg-agent
  as_user gpg-connect-agent /bye >/dev/null 2>&1
  local grip
  for grip in $(as_user gpg --with-colons -K 2>/dev/null | awk -F: '$1 == "ssb" && $15 != "#" {k = 1} $1 == "grp" && k {print $10; k = 0}'); do
    printf '%s' "$1" | as_user /usr/lib/gnupg/gpg-preset-passphrase --preset "$grip"
  done
}
clave() { as_user "$repo/packages/clave.sh" "$@"; }
build() { as_user "$repo/packages/build.sh" "$@"; }
build_with_all() { as_user env GNUPGHOME="$home/todo-junto" "$repo/packages/build.sh" --repo "$main" "$sub"; }
roles() { clave ver > "$base/ver"; main=$(sed -n 's/.*--repo \(\S*\) .*/\1/p' "$base/ver"); sub=$(sed -n 's/.*--repo \S* //p' "$base/ver"); }

# make <carpeta con PKGBUILD>: compila y deja el paquete en dist, como build.sh.
make_package() {
  local name=${1##*/}
  rm -f "$repo/packages/dist/$name"-[0-9]*.pkg.tar.zst
  as_user env -C "$1" PKGDEST="$repo/packages/dist" makepkg -df --noconfirm >"$base/salida" 2>&1 || { tail -20 "$base/salida"; die "makepkg $name"; }
}
# version <n>: una versión nueva del paquete de prueba.
version() { sed -i "s/^pkgver=.*/pkgver=$1/" "$repo/packages/ensayo-liminal/PKGBUILD"; make_package "$repo/packages/ensayo-liminal"; }
publish() { rm -rf "$server"; mkdir -p "$server"; cp -r "$repo/packages/dist/repo/." "$server/"; chmod -R a+rX "$server"; }
sign_and_publish() { unlock "$1"; must "build.sh --repo firma y comprueba" build --repo "$main" "$sub"; publish; }

client() { pacman --config "$conf" --noconfirm "$@"; }
# Sin lo descargado antes: pacman no vuelve a bajar una lista si la fecha del archivo no cambia.
update() { rm -f /var/cache/pacman/pkg/{ensayo-liminal,liminal-keyring}-* /var/lib/pacman/sync/liminal.*; client -Syu; }
installed() { pacman -Q ensayo-liminal | cut -d' ' -f2; }
later() { timedatectl set-ntp false 2>/dev/null || true; date -s "$1" >/dev/null; as_user gpgconf --kill gpg-agent; }
save_client() { rm -rf "$base/llavero"; gpgconf --homedir /etc/pacman.d/gnupg --kill all; cp -a /etc/pacman.d/gnupg "$base/llavero"; }
old_client() { gpgconf --homedir /etc/pacman.d/gnupg --kill all; rm -rf /etc/pacman.d/gnupg; cp -a "$base/llavero" /etc/pacman.d/gnupg; }

title "Preparación"
umount "$base"/usb? 2>/dev/null || true
userdel -rf "$user" 2>/dev/null || true
rm -rf "$base" "$server"
mkdir -p "$base"
useradd -m "$user"
home=$(getent passwd "$user" | cut -d: -f6)
install -d -m 700 -o "$user" "$home/.gnupg"
echo allow-preset-passphrase > "$home/.gnupg/gpg-agent.conf"
repo=$home/liminal
mkdir -p "$repo"/packages/{dist,ensayo-liminal}
cp -r "$src"/{build.sh,clave.sh,liminal-keyring} "$repo/packages/"
rm -f "$repo"/packages/liminal-keyring/{liminal.gpg,liminal-trusted,liminal-revoked,*.pkg.tar.zst}
# shellcheck disable=SC2016 # lo sustituye pacman
echo 'Server = file:///srv/$repo/$arch' > "$repo/packages/liminal-keyring/liminal-mirrorlist"
# shellcheck disable=SC2016 # lo sustituye makepkg
printf '%s\n' 'pkgname=ensayo-liminal' 'pkgver=1' 'pkgrel=1' 'pkgdesc="Paquete de prueba"' 'arch=(any)' 'license=(GPL-3.0-or-later)' \
  'package() { install -d "$pkgdir/usr/share/ensayo-liminal"; echo "$pkgver" > "$pkgdir/usr/share/ensayo-liminal/version"; }' > "$repo/packages/ensayo-liminal/PKGBUILD"
chown -R "$user:" "$home"
for i in 1 2 3; do
  truncate -s 40M "$base/usb$i.img"; mkfs.vfat "$base/usb$i.img" >/dev/null
  mkdir "$base/usb$i"; mount -o "loop,uid=$user,gid=$user" "$base/usb$i.img" "$base/usb$i"
done
usb1=$base/usb1 usb2=$base/usb2
pacman -R --noconfirm ensayo-liminal liminal-keyring >/dev/null 2>&1 || true
rm -f /etc/pacman.d/liminal-mirrorlist /var/lib/pacman/sync/liminal.db*
sed -i '/^\[liminal\]$/,/^$/d' /etc/pacman.conf # Lo añade liminal-keyring al instalarse
gpg --homedir /etc/pacman.d/gnupg --with-colons --list-keys '=Liminal OS (paquetes)' 2>/dev/null | awk -F: '$1 == "pub" {k = 1} $1 == "fpr" && k {print $10; k = 0}' |
  while read -r old; do pacman-key --delete "$old" >/dev/null 2>&1; done || true
printf '%s\n' '[options]' 'Architecture = auto' 'SigLevel = Required DatabaseOptional' 'LocalFileSigLevel = Optional' \
  '[liminal]' 'SigLevel = Required' 'Include = /etc/pacman.d/liminal-mirrorlist' > "$conf"
[[ -d /etc/pacman.d/gnupg/private-keys-v1.d ]] || { pacman-key --init; pacman-key --populate archlinux; } >/dev/null 2>&1
echo "  listo"

title "Crear la clave"
cannot "no acepta la misma memoria dos veces" clave crear "$usb1" "$usb1"
cannot "no acepta una carpeta del disco" clave crear "$usb1" "$home"
printf '%s\n' "$usb_pass" "$usb_pass" "$usb_pass" "$usb_pass" "$day_pass" "$day_pass" > "$base/claves"
must "clave.sh crear (y rechaza la misma contraseña para las dos cosas)" clave crear "$usb1" "$usb2" < "$base/claves"
roles
reserve=$(sed -n 's/^Subclave de reserva: *//p' "$usb1/liminal-clave/LEEME.txt")
have=$(as_user gpg --with-colons -K 2>/dev/null | awk -F: '$1 ~ /^(sec|ssb)$/ {k = $15 != "#"} $1 == "fpr" && k {print $10; k = 0}')
[[ $have == "$sub" && $sub != "$reserve" ]] || die "en el equipo no está solo la de cada día: $have"
ok "en el equipo, solo la subclave de cada día"
[[ -z $(find "$home" /dev/shm /tmp \( -name '*.rev' -o -name principal.asc -o -name 'liminal-clave.*' \) 2>/dev/null) ]] || die "quedan restos de la clave en el equipo"
ok "ni la revocación ni restos en el disco o en la memoria"
cmp "$usb1/liminal-clave/principal.asc" "$usb2/liminal-clave/principal.asc"
grep -q 'BEGIN PGP PUBLIC KEY' "$usb1/liminal-clave/revocacion.rev"
ok "las dos memorias llevan la clave entera y la revocación"

title "Firmar y verificar"
make_package "$repo/packages/liminal-keyring"
version 1
cannot "no firma con la de reserva" build --repo "$main" "$reserve"
cannot "no firma si falta la subclave" build --repo "$main"
# Como la dejaba la guía anterior: con la de reserva y la principal también en el equipo.
as_user cp -r "$home/.gnupg" "$home/todo-junto"
as_user gpg --homedir "$home/todo-junto" --batch --quiet --import "$usb1/liminal-clave/principal.asc" 2>/dev/null
cannot "no firma con la clave entera en el equipo" build_with_all; said "también la clave principal"
sign_and_publish "$day_pass"
# En los equipos de verdad ya viene en la imagen.
must "liminal-keyring se instala y pacman reconoce la clave" pacman -U --noconfirm "$repo"/packages/dist/liminal-keyring-*.pkg.tar.zst
must "un equipo instala desde [liminal]" client -Sy ensayo-liminal
[[ $(installed) == 1-1 ]]

title "Un byte cambiado"
version 2
sign_and_publish "$day_pass"
# flip <archivo> <posición>: cambia un solo bit, y comprueba que lo ha hecho.
flip() {
  local new; cp "$1" "$base/antes"
  new=$(printf '%03o' $(( $(od -An -tu1 -j "$2" -N1 "$1") ^ 1 )))
  # shellcheck disable=SC2059 # el formato es el propio byte
  printf "\\$new" | dd of="$1" bs=1 seek="$2" conv=notrunc status=none
  [[ $(cmp -l "$base/antes" "$1" | wc -l) == 1 ]] || die "no se cambió un byte de $1"
}
flip "$server"/x86_64/ensayo-liminal-2-1-any.pkg.tar.zst 200
cannot "un paquete con un byte cambiado no se instala" update
[[ $(installed) == 1-1 ]]
publish; flip "$server/x86_64/liminal.db" 60
cannot "una lista con un byte cambiado se rechaza" update
publish; rm "$server"/x86_64/liminal.db.sig
cannot "una lista sin firma se rechaza" update
publish
must "con los archivos buenos se actualiza" update
[[ $(installed) == 2-1 ]]

title "La imagen"
iso=$home/liminal-os-2026.01.01-x86_64.iso
as_user dd if=/dev/urandom of="$iso" bs=1M count=8 status=none
# shellcheck disable=SC2016 # se expande en el otro bash
as_user bash -c 'cd "$HOME"; f=$(basename "$1"); sha256sum "$f" > "$f.sha256"' _ "$iso"
unlock "$day_pass"
must "build.sh --iso firma la imagen" build --iso "$main" "$sub" "$iso"
public=$repo/packages/liminal-keyring/liminal.gpg
must "cualquiera la comprueba con la clave pública" gpgv --keyring "$public" "$iso.sig" "$iso"
flip "$iso" 5000000
cannot "con un byte cambiado, gpgv la rechaza" gpgv --keyring "$public" "$iso.sig" "$iso"; said BAD
cannot "y build.sh no la firma" build --iso "$main" "$sub" "$iso"

title "Se pasa la fecha de la subclave de cada día (25 meses después)"
later '+25 months'
version 3
cannot "build.sh se niega a firmar" build --repo "$main" "$sub"; said "ha caducado"
cannot "y los equipos rechazan la lista" update; said expired
printf '%s\n' "$usb_pass" "$new_pass" "$new_pass" > "$base/claves"
must "clave.sh cambiar pasa a la de reserva" clave cambiar "$usb1" "$usb2" < "$base/claves"
roles
[[ $sub == "$reserve" ]] || die "la de reserva no ha pasado a ser la de cada día"
make_package "$repo/packages/liminal-keyring"
sign_and_publish "$new_pass"
must "que los equipos ya conocían: se actualizan solos, sin preguntas" update
[[ $(installed) == 3-1 && $(pacman -Q liminal-keyring) == *" 2-1" ]]

title "Renovar a tiempo (45 meses)"
save_client
later '+20 months'
printf '%s\n' "$usb_pass" > "$base/claves"
must "clave.sh renovar" clave renovar "$usb1" "$usb2" < "$base/claves"
make_package "$repo/packages/liminal-keyring"
version 4
sign_and_publish "$new_pass"
must "los equipos reciben la fecha nueva" update
later '+17 months'
version 5
sign_and_publish "$new_pass"
must "pasada la fecha antigua (62 meses) todo sigue" update
[[ $(installed) == 5-1 ]]
old_client
cannot "un equipo que no se actualizó en todo ese tiempo la rechaza" update; said expired
rm -f /var/lib/pacman/sync/liminal.db* # Con una lista rechazada, pacman no instala nada
must "se arregla instalando a mano el liminal-keyring nuevo" pacman -U --noconfirm "$repo"/packages/dist/liminal-keyring-*.pkg.tar.zst
must "y vuelve a actualizarse" update

title "Robo de la subclave de cada día"
as_user cp -r "$home/.gnupg" "$home/robado"
old=$sub
# El ladrón publica con ella un paquete suyo.
thief_sign() { as_user gpg --homedir "$home/robado" --batch --pinentry-mode loopback --passphrase "$new_pass" -u "$old!" -o - -b "$1" > "$1.sig" 2>/dev/null; }
thief() {
  rm -rf "$server"; mkdir -p "$server/x86_64"
  cp "$repo"/packages/dist/{ensayo-liminal,liminal-keyring}-*.pkg.tar.zst "$server/x86_64/"
  local f
  for f in "$server"/x86_64/*.zst; do thief_sign "$f"; done
  repo-add -q "$server/x86_64/liminal.db.tar.gz" "$server"/x86_64/*.zst >/dev/null
  thief_sign "$server/x86_64/liminal.db.tar.gz"; cp "$server/x86_64/liminal.db.tar.gz.sig" "$server/x86_64/liminal.db.sig"
}
version 6; thief
must "antes de anularla, lo que firma el ladrón se acepta: por eso corre prisa" update
[[ $(installed) == 6-1 ]]
reserve=$(sed -n 's/^Subclave de reserva: *//p' "$usb1/liminal-clave/LEEME.txt")
printf '%s\n' "no es esta clave" "$usb_pass" "$day_pass" "$day_pass" > "$base/claves"
must "clave.sh cambiar (y rechaza una contraseña mala)" clave cambiar "$usb1" "$usb2" < "$base/claves"
roles
[[ $sub == "$reserve" && $sub != "$old" ]] || die "la de reserva no ha pasado a ser la de cada día"
ok "la de reserva es ahora la de cada día, y hay otra de reserva"
cannot "la anulada ya no firma" build --repo "$main" "$old"
cannot "ni se firma con el liminal-keyring de antes en dist" build --repo "$main" "$sub"
make_package "$repo/packages/liminal-keyring"
version 7
sign_and_publish "$day_pass"
must "los equipos se actualizan solos, sin preguntas" update
[[ $(installed) == 7-1 ]]
version 8; thief
cannot "y desde entonces rechazan lo que firme el ladrón" update
[[ $(installed) == 7-1 ]]

title "Un equipo nuevo para firmar"
as_user gpgconf --kill gpg-agent
as_user mv "$home/.gnupg" "$home/equipo-viejo"
install -d -m 700 -o "$user" "$home/.gnupg"
echo allow-preset-passphrase > "$home/.gnupg/gpg-agent.conf"; chown "$user:" "$home/.gnupg/gpg-agent.conf"
cannot "sin la subclave no se firma" build --repo "$main" "$sub"
printf '%s\n' "$usb_pass" "$new_pass" "$new_pass" > "$base/claves"
must "clave.sh diaria la recupera de una memoria" clave diaria "$usb2" < "$base/claves"
sign_and_publish "$new_pass"
must "y se sigue publicando" update
[[ $(installed) == 8-1 ]]

title "Cinco años más sin tocar nada"
later '+70 months'
printf '%s\n' "$usb_pass" > "$base/claves"
must "aunque haya caducado hasta la principal, clave.sh renovar la recupera" clave renovar "$usb1" "$usb2" < "$base/claves"
[[ -z $(find "$home" /dev/shm /tmp \( -name '*.rev' -o -name principal.asc -o -name 'liminal-clave.*' \) 2>/dev/null) ]] || die "quedan restos de la clave en el equipo"
ok "ninguna de las órdenes ha dejado restos en el equipo"

title "Todo bien: $count comprobaciones"
