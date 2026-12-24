#!/usr/bin/env bash
# La clave que firma los paquetes y la imagen. La guía, paso a paso, está en docs/repositorio.md.
#   packages/clave.sh crear   <usb 1> <usb 2>   crea la clave, la guarda en las dos memorias y deja aquí solo la de cada día
#   packages/clave.sh diaria  <usb>             pone en este equipo la de cada día (equipo nuevo)
#   packages/clave.sh cambiar <usb 1> <usb 2>   anula la de cada día (robo, pérdida o caducada) y pasa a usar la de reserva
#   packages/clave.sh renovar <usb 1> <usb 2>   aplaza la caducidad
#   packages/clave.sh ver                       huellas, fechas y las órdenes para firmar
# La clave principal y la de reserva solo están en las memorias USB. Aquí se abren en memoria, nunca en el disco.
set -euo pipefail
export LC_ALL=C
umask 077
ulimit -c 0

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
keys=$here/liminal-keyring
folder=liminal-clave
name='Liminal OS (paquetes)'
mem='' pass='' copies='' daily=''

die() { echo "Error: $*" >&2; exit 1; }

cleanup() {
  [[ -n $mem ]] || return 0
  local h
  for h in "$mem"/*/; do
    gpgconf --homedir "$h" --kill all 2>/dev/null || true
    gpgconf --homedir "$h" --remove-socketdir 2>/dev/null || true
  done
  rm -rf "$mem"
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

# Un sitio en memoria. Con intercambio en un disco, lo que hay en memoria puede acabar escrito en él.
open_memory() {
  [[ $(stat -f -c %T /dev/shm) == tmpfs ]] || die "/dev/shm no está en memoria"
  if awk 'NR > 1 && $1 !~ /^\/dev\/zram/ {f = 1} END {exit !f}' /proc/swaps; then
    die "este equipo usa memoria de intercambio en el disco, y la clave podría quedar escrita en él.
Desactívala mientras dura esto con «sudo swapoff -a»; al terminar, «sudo swapon -a» o reinicia."
  fi
  mem=$(mktemp -d /dev/shm/liminal-clave.XXXXXX)
  mkdir "$mem/clave"
}

# gpg con la clave en memoria. La contraseña va por un descriptor: ni en los argumentos ni en el entorno.
g() { g_in clave "$@"; }
g_in() {
  local home=$mem/$1; shift
  gpg --homedir "$home" --batch --yes --quiet --no-tty --pinentry-mode loopback --passphrase-fd 3 "$@" 3< <(printf '%s\n' "$pass")
}

# ask <texto>: la deja en $reply.
ask() {
  printf '%s: ' "$1" >&2
  IFS= read -rs reply || die "falta la contraseña"
  echo >&2
}

ask_new() {
  local first
  while true; do
    ask "$1"; first=$reply
    (( ${#first} >= 12 )) || { echo "Usa doce caracteres o más: cuatro palabras al azar van bien." >&2; continue; }
    ask "Otra vez"
    [[ $reply != "$first" ]] || return 0
    echo "No coinciden." >&2
  done
}

# El disco físico de una carpeta: dos particiones de la misma memoria no son dos copias.
disk_of() { lsblk -nrso NAME "$(findmnt -nvo SOURCE --target "$1")" 2>/dev/null | tail -1; }

check_usb() {
  local usb disk seen=()
  seen=("$(disk_of /)" "$(disk_of "$HOME")")
  for usb; do
    [[ -d $usb && -w $usb ]] || die "no se puede escribir en «$usb»: conecta la memoria y ábrela en Archivos"
    disk=$(disk_of "$usb")
    [[ -n $disk ]] || die "«$usb» no es una memoria USB"
    [[ " ${seen[*]} " != *" $disk "* ]] || die "«$usb» está en el disco del equipo o en la misma memoria que la otra: hacen falta dos distintas"
    seen+=("$disk")
  done
}

primary_of() { gpg --homedir "$mem/clave" --with-colons --list-keys | awk -F: '$1 == "fpr" {print $10; exit}'; }

# Las subclaves sin anular, de la más antigua a la más nueva: la primera es la de cada día y la última, la de reserva.
subkeys() {
  gpg --homedir "$mem/clave" --with-colons --list-keys "$primary" |
    awk -F: '$1 == "sub" {ok = $2 != "r"} $1 == "fpr" && ok {print $10; ok = 0}'
}

read_roles() {
  local all
  mapfile -t all < <(subkeys)
  (( ${#all[@]} == 2 )) || die "la clave tiene ${#all[@]} subclaves en uso, y deberían ser dos"
  daily=${all[0]} reserve=${all[1]}
}

# load <usb>: abre en memoria la copia de una memoria USB y comprueba la contraseña.
load() {
  local file=$1/$folder/principal.asc
  [[ -f $file ]] || die "en «$1» no está $folder/principal.asc"
  g --import "$file" 2>/dev/null || die "la copia de «$1» está dañada: prueba con la otra memoria"
  primary=$(primary_of)
  read_roles
  while true; do
    ask "Contraseña de las memorias USB"; pass=$reply
    # Exportar la pide, y vale también con la clave caducada, que no puede firmar.
    ! g --export-secret-keys "$primary" >/dev/null 2>&1 || break
    echo "No es esa." >&2
  done
}

same_copies() {
  cmp -s "$1/$folder/principal.asc" "$2/$folder/principal.asc" ||
    die "las dos memorias no guardan la misma clave. En LEEME.txt pone la fecha de cada una: copia la carpeta $folder de la más nueva en la otra"
}

# prepare_copies: lo que va a cada memoria, cifrado con la contraseña de las memorias.
prepare_copies() {
  copies=$mem/$folder
  mkdir "$copies"
  g --armor --export-secret-keys "$primary" > "$copies/principal.asc"
  g --export "$primary" > "$copies/liminal.gpg"
  cp "$1" "$copies/revocacion.rev"
  cat > "$copies/LEEME.txt" <<EOF
La clave que firma los paquetes y la imagen de Liminal OS.
Quien tenga principal.asc y su contraseña puede instalar lo que quiera en todos los equipos con Liminal OS.

Guarda esta memoria lejos del ordenador y de la otra copia. No la uses para nada más ni subas nada de aquí a internet.
La contraseña, en papel y en un tercer sitio. Sin ella, la copia no sirve.

principal.asc    La clave entera, cifrada: la principal, la de cada día y la de reserva.
revocacion.rev   Para anularlo todo si pierdes las dos memorias o la contraseña. No está cifrado.
liminal.gpg      La parte pública. Esta sí la puede ver cualquiera.

Huella de la clave principal: $primary
Subclave de cada día:         $daily
Subclave de reserva:          $reserve
Copia hecha el:               $(date +%F)

Qué hacer en cada caso: docs/repositorio.md, en https://github.com/neronapier/hyperland-liminal
EOF
}

# save <usb>...: escribe la copia, la vuelve a leer de la memoria USB y comprueba que se puede firmar con ella.
save() {
  local usb f
  for usb; do
    rm -rf "${usb:?}/$folder.nueva"
    cp -r --no-preserve=mode,ownership "$copies" "$usb/$folder.nueva"
    for f in "$copies"/*; do
      # Vacía lo que el sistema recuerda del archivo: la comparación lee la memoria USB de verdad.
      dd of="$usb/$folder.nueva/${f##*/}" oflag=nocache conv=notrunc,fdatasync count=0 status=none
      cmp -s "$f" "$usb/$folder.nueva/${f##*/}" || die "«$usb» no guarda bien los archivos: usa otra memoria. No se ha cambiado nada en este equipo"
    done
    rm -rf "$mem/prueba"; mkdir "$mem/prueba"
    g_in prueba --import "$usb/$folder.nueva/principal.asc" 2>/dev/null
    for f in "$daily" "$reserve"; do
      g_in prueba --local-user "$f!" --output - --detach-sign "$copies/LEEME.txt" >/dev/null || die "la copia de «$usb» no funciona"
    done
    gpgconf --homedir "$mem/prueba" --kill all
  done
  for usb; do
    rm -rf "${usb:?}/$folder"
    mv "$usb/$folder.nueva" "$usb/$folder"
    sync -f "$usb"
    echo ":: Copia guardada y comprobada: $usb/$folder"
  done
}

# install_daily: en el llavero de este usuario, solo la subclave de cada día, con su propia contraseña.
install_daily() {
  local usb_pass=$pass
  while true; do
    ask_new "Contraseña nueva para firmar en este equipo, distinta de la de las memorias"
    [[ $reply == "$usb_pass" ]] || break
    echo "Es la de las memorias: usa otra." >&2
  done
  printf '%s\n%s\n' "$usb_pass" "$reply" |
    gpg --homedir "$mem/clave" --quiet --no-tty --pinentry-mode loopback --command-fd 0 --status-fd 1 --passwd "$primary" > "$mem/estado" 2>/dev/null
  grep -q 'SUCCESS keyedit.passwd' "$mem/estado" || die "no se pudo poner la contraseña nueva"
  pass=$reply
  g --export-secret-subkeys "$daily!" | gpg --batch --quiet --import
  g --export "$primary" | gpg --batch --quiet --import
  check_here
  pass=$usb_pass
}

# check_here: de esta clave, en este equipo solo puede estar la subclave de cada día.
check_here() {
  local here_keys
  here_keys=$(gpg --batch --with-colons --list-secret-keys "$primary" 2>/dev/null |
    awk -F: '$1 == "sec" || $1 == "ssb" {ok = $15 != "#"} $1 == "fpr" && ok {print $10; ok = 0}' || true)
  [[ $here_keys == "$daily" ]] || die "en el llavero de este equipo hay algo más que la subclave de cada día:
${here_keys:-(nada)}
Mira «gpg -K» y docs/repositorio.md antes de seguir"
}

no_key_here() {
  ! gpg --batch --list-secret-keys "=$name" >/dev/null 2>&1 || die "en este equipo ya hay una clave «$name»: mira «packages/clave.sh ver»"
}

# public: los archivos que se confirman en git.
public() {
  g --export "$primary" > "$keys/liminal.gpg"
  echo "$primary:4:" > "$keys/liminal-trusted"
  [[ -f $keys/liminal-revoked ]] || : > "$keys/liminal-revoked"
  chmod 644 "$keys"/liminal{.gpg,-trusted,-revoked}
}

# Sin una versión mayor, los equipos no reciben la clave cambiada.
bump() {
  local old
  old=$(sed -n 's/^pkgver=\([0-9]\+\)$/\1/p' "$keys/PKGBUILD")
  sed -i "s/^pkgver=.*/pkgver=$((old + 1))/; s/^pkgrel=.*/pkgrel=1/" "$keys/PKGBUILD"
  echo ":: liminal-keyring pasa a la versión $((old + 1))"
}

show_orders() {
  cat <<EOF

Huella de la clave principal (pública, para la web):
  $primary
Para firmar los paquetes:
  packages/build.sh --repo $primary $daily
Para firmar la imagen:
  packages/build.sh --iso $primary $daily <imagen.iso>
EOF
}

create() {
  local spare
  [[ ! -e $keys/liminal.gpg ]] || die "ya hay una clave en packages/liminal-keyring. Para cambiarla: packages/clave.sh cambiar"
  no_key_here
  check_usb "$@"
  for spare; do [[ ! -e $spare/$folder ]] || die "en «$spare» ya hay una clave guardada: usa otra memoria"; done
  open_memory
  ask_new "Contraseña nueva para las memorias USB (apúntala en papel)"; pass=$reply
  g --quick-generate-key "$name" ed25519 cert 5y 2>/dev/null
  primary=$(primary_of)
  g --quick-add-key "$primary" ed25519 sign 2y
  g --quick-add-key "$primary" ed25519 sign 5y
  read_roles
  prepare_copies "$mem/clave/openpgp-revocs.d/$primary.rev"
  save "$@"
  public
  install_daily
  echo ":: Hecho. Saca las dos memorias y guárdalas en sitios distintos."
  show_orders
}

take_daily() {
  no_key_here
  check_usb "$1"
  open_memory
  load "$1"
  install_daily
  echo ":: Hecho. Saca la memoria y vuelve a guardarla."
  show_orders
}

change() {
  local old new index
  check_usb "$@"
  open_memory
  load "$1"
  same_copies "$@"
  old=$daily new=$reserve
  index=$(gpg --homedir "$mem/clave" --with-colons --list-keys "$primary" |
    awk -F: -v f="$old" '$1 == "sub" {n++} $1 == "fpr" && $10 == f {print n; exit}')
  # Motivo 1, «ya no es segura»: deja de valer también lo que ya firmó.
  printf '%s\n' y 1 '' y |
    gpg --homedir "$mem/clave" --quiet --no-tty --pinentry-mode loopback --passphrase-fd 3 --command-fd 0 --status-fd 1 \
      --edit-key "$primary" "key $index" revkey save 3< <(printf '%s\n' "$pass") > "$mem/estado" 2>&1 || true
  g --quick-add-key "$primary" ed25519 sign 5y
  read_roles
  [[ $daily == "$new" && $reserve != "$old" ]] || die "no se pudo anular la subclave; las memorias siguen como estaban"
  prepare_copies "$1/$folder/revocacion.rev"
  save "$@"
  public
  bump
  # La anulada ya no sirve aquí.
  gpg --batch --yes --quiet --delete-secret-keys "$old!" 2>/dev/null || true
  install_daily
  echo ":: Hecho. La de reserva firma desde ahora, y hay otra de reserva nueva. Publica una versión cuanto antes:
   los equipos dejan de aceptar la anulada cuando se actualizan."
  show_orders
}

renew() {
  check_usb "$@"
  open_memory
  load "$1"
  same_copies "$@"
  g --quick-set-expire "$primary" 5y
  g --quick-set-expire "$primary" 5y "$reserve"
  g --quick-set-expire "$primary" 2y "$daily"
  prepare_copies "$1/$folder/revocacion.rev"
  save "$@"
  g --export "$primary" | gpg --batch --quiet --import
  public
  bump
  echo ":: Hecho. Publica una versión antes de la fecha antigua: quien se actualice más tarde no la reconocerá."
  show
}

show() {
  [[ -f $keys/liminal.gpg ]] || die "todavía no hay clave: packages/clave.sh crear <usb 1> <usb 2>"
  [[ -n $mem ]] || mem=$(mktemp -d /dev/shm/liminal-clave.XXXXXX)
  rm -rf "$mem/clave"; mkdir "$mem/clave"
  gpg --homedir "$mem/clave" --batch --quiet --import "$keys/liminal.gpg"
  primary=$(primary_of)
  read_roles
  echo "Caducan:"
  gpg --homedir "$mem/clave" --with-colons --list-keys "$primary" |
    awk -F: -v p="$primary" -v d="$daily" -v r="$reserve" '
      BEGIN {name[p] = "la principal"; name[d] = "la de cada día"; name[r] = "la de reserva"}
      $1 == "pub" || $1 == "sub" {t = $7}
      $1 == "fpr" && $10 in name {printf "  %s  %s\n", strftime("%Y-%m-%d", t), name[$10]}'
  check_here
  show_orders
}

(( EUID != 0 )) || die "no lo ejecutes como root"
for tool in gpg gpgconf findmnt lsblk; do command -v "$tool" >/dev/null || die "falta $tool"; done
case ${1:-}:$# in
  crear:3) create "$2" "$3" ;;
  diaria:2) take_daily "$2" ;;
  cambiar:3) change "$2" "$3" ;;
  renovar:3) renew "$2" "$3" ;;
  ver:1) show ;;
  *) sed -n '2,8s/^# \?//p' "${BASH_SOURCE[0]}"; exit 2 ;;
esac
