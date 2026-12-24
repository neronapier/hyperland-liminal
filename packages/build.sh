#!/usr/bin/env bash
# Compila todos los paquetes en un Arch limpio, sin root, y los deja en packages/dist/ con SHA256SUMS.
# Uso: packages/build.sh [paquete...]      Necesita pacman, unshare y un rango en /etc/subuid y /etc/subgid.
#      packages/build.sh --repo <principal> <subclave>               Con lo que hay en dist/, prepara en dist/repo/ el repositorio firmado.
#      packages/build.sh --iso <principal> <subclave> <imagen.iso>   Firma la imagen, ya fuera de la máquina que la construyó.
#      Las dos huellas las da «packages/clave.sh ver». La clave privada solo la toca gpg, que pide su contraseña.
#   LIMINAL_BUILD_DIR   carpeta de trabajo (por defecto ~/.cache/liminal-build/pkg)
#   LIMINAL_BASE_ROOT   Arch ya preparado que copiar, en vez de descargar uno
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(dirname "$here")
work=${LIMINAL_BUILD_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/liminal-build/pkg}
root=$work/builder
dist=$here/dist
mirror='https://geo.mirror.pkgbuild.com/$repo/os/$arch'

die() { echo "Error: $*" >&2; exit 1; }
# Root solo dentro de un espacio de nombres propio.
fakeroot_ns() { unshare --map-auto --map-root-user --mount --pid --fork --uts "$@"; }

# in_root <orden...>: ejecuta dentro del Arch aislado.
in_root() {
  fakeroot_ns bash -c '
    set -e
    R=$1; shift
    mount --bind "$R" "$R"
    mount -t proc proc "$R/proc"
    mount -t tmpfs tmpfs "$R/run"
    mount -t tmpfs -o mode=755 tmpfs "$R/dev"
    mkdir "$R/dev/shm"; mount -t tmpfs tmpfs "$R/dev/shm"
    for d in null zero full random urandom; do touch "$R/dev/$d"; mount --bind "/dev/$d" "$R/dev/$d"; done
    ln -s /proc/self/fd "$R/dev/fd"
    cp -L /etc/resolv.conf "$R/etc/resolv.conf"
    exec env -i PATH=/usr/bin HOME=/root LANG=C.UTF-8 TERM=dumb chroot "$R" "$@"' _ "$root" "$@"
}

# signer <principal> <subclave>: la subclave es de esa clave, los equipos la conocen, vale hoy y es la única que hay aquí.
signer() {
  main=$1 sub=$2
  local keys=$here/liminal-keyring state have
  [[ $main =~ ^[0-9A-F]{40}$ && $sub =~ ^[0-9A-F]{40}$ ]] || die "faltan las dos huellas completas, sin espacios: las da «packages/clave.sh ver»"
  grep -qx "$main:4:" "$keys/liminal-trusted" 2>/dev/null || die "liminal-keyring no trae la clave $main (docs/repositorio.md)"
  known=$(mktemp -d); trap 'rm -rf "$known"' EXIT
  gpg --homedir "$known" --batch --quiet --import "$keys/liminal.gpg"
  state=$(gpg --homedir "$known" --batch --with-colons --list-keys "$main" 2>/dev/null |
    awk -F: -v f="$sub" '$1 == "sub" {s = $2 ":" $12} $1 == "fpr" && $10 == f && s {print s}')
  case $state in
    r:*) die "la subclave $sub está anulada" ;;
    e:*) die "la subclave $sub ha caducado: packages/clave.sh renovar, o cambiar si los equipos ya no la aceptan" ;;
    *:*s*) ;;
    *) die "la subclave $sub no es de la clave $main" ;;
  esac
  # Campo 15: «#» si la parte secreta no está en este equipo.
  have=$(gpg --batch --with-colons --list-secret-keys "$main" 2>/dev/null |
    awk -F: '$1 == "sec" || $1 == "ssb" {ok = $15 != "#"} $1 == "fpr" && ok {print $10; ok = 0}' || true)
  [[ " ${have//$'\n'/ } " == *" $sub "* ]] || die "en este equipo no está la subclave $sub: packages/clave.sh diaria <usb>"
  [[ $have == "$sub" ]] || die "en este equipo está también la clave principal o la de reserva, que solo deben estar en las memorias USB.
Quítalas con «gpg --delete-secret-keys $main» y vuelve a poner la de cada día con «packages/clave.sh diaria <usb>»"
}

# signed <firma> <archivo>: como lo verá quien solo tiene la clave pública. gpg da por buena una firma de una clave caducada.
signed() {
  local out
  out=$(gpg --homedir "$known" --batch --status-fd 1 --verify "$1" "$2" 2>/dev/null) || die "firma no válida: $1"
  [[ $out == *"[GNUPG:] GOODSIG "* && $out == *"[GNUPG:] VALIDSIG $sub "*" $main"* ]] || die "no está firmado con la subclave $sub: $1"
}

# make_repo: lo que se sube al servidor.
make_repo() {
  local out=$dist/repo/x86_64 f n names
  compgen -G "$dist/liminal-keyring-*.pkg.tar.zst" >/dev/null || die "falta liminal-keyring en dist: compílalo antes"
  bsdtar -xOf "$dist"/liminal-keyring-*.pkg.tar.zst usr/share/pacman/keyrings/liminal.gpg 2>/dev/null | cmp -s - "$here/liminal-keyring/liminal.gpg" ||
    die "el liminal-keyring de dist no lleva la clave de ahora, o hay más de uno: confírmala en git y compílalo otra vez"
  # Va delante de Arch: un paquete ya retirado de packages/ que siguiera en dist taparía el suyo para siempre.
  names=$(for f in "$here"/*/PKGBUILD; do bash -c 'source "$1"; printf "%s\n" "${pkgname[@]}"' _ "$f"; done)
  for f in "$dist"/*.pkg.tar.zst; do
    n=$(bsdtar -xOf "$f" .PKGINFO | sed -n 's/^pkgname = //p')
    grep -qxF -- "$n" <<<"$names" || die "$n no está en packages/: borra ${f##*/} de dist (docs/repositorio.md)"
  done
  rm -rf "$dist/repo"; mkdir -p "$out" "$dist/repo/fuentes"
  cp "$dist"/*.pkg.tar.zst "$out/"
  # La GPL pide que el código fuente esté en el mismo sitio que el binario.
  ! compgen -G "$dist/*.src.tar.gz" >/dev/null || cp "$dist"/*.src.tar.gz "$dist/repo/fuentes/"
  for f in "$out"/*.pkg.tar.zst; do gpg --local-user "$sub!" --detach-sign --no-armor "$f"; done
  repo-add --quiet --sign --key "$sub!" "$out/liminal.db.tar.gz" "$out"/*.pkg.tar.zst
  # Son enlaces, y no todos los servidores los siguen.
  for f in db files; do
    cp --remove-destination "$out/liminal.$f.tar.gz" "$out/liminal.$f"
    cp --remove-destination "$out/liminal.$f.tar.gz.sig" "$out/liminal.$f.sig"
  done
  rm -f "$out"/*.old "$out"/*.old.sig
  for f in "$out"/*.pkg.tar.zst "$out"/liminal.{db,files}{,.tar.gz}; do signed "$f.sig" "$f"; done
  echo ":: Repositorio firmado y comprobado: $dist/repo"
}

# sign_iso <imagen.iso>: antes comprueba que ha llegado entera desde la máquina que la construyó.
sign_iso() {
  local iso=$1
  [[ -f $iso && -f $iso.sha256 ]] || die "hacen falta la imagen y su .sha256, los dos que deja os/build.sh"
  ( cd "$(dirname "$iso")"; sha256sum --quiet --strict -c "${iso##*/}.sha256" ) || die "la imagen no coincide con su .sha256: cópiala otra vez"
  rm -f "$iso.sig"
  gpg --local-user "$sub!" --detach-sign --no-armor "$iso"
  signed "$iso.sig" "$iso"
  echo ":: Imagen firmada y comprobada: $iso.sig"
}

(( EUID != 0 )) || die "no lo ejecutes como root"
case ${1:-} in
  --repo) signer "${2:-}" "${3:-}"; make_repo; exit ;;
  --iso) signer "${2:-}" "${3:-}"; sign_iso "${4:-}"; exit ;;
esac
[[ $(uname -m) == x86_64 ]] || die "solo x86_64"

if (( $# )); then pkgs=("$@"); else
  pkgs=(); for f in "$here"/*/PKGBUILD; do pkgs+=("$(basename "$(dirname "$f")")"); done
  if [[ ! -f $here/liminal-keyring/liminal.gpg || ! -f $here/liminal-keyring/liminal-mirrorlist ]]; then
    echo "Aviso: sin clave ni servidor propios, no se compila liminal-keyring (docs/repositorio.md)." >&2
    for i in "${!pkgs[@]}"; do [[ ${pkgs[i]} != liminal-keyring ]] || unset "pkgs[i]"; done
  fi
fi
for p in "${pkgs[@]}"; do [[ -f $here/$p/PKGBUILD ]] || die "no existe el paquete $p"; done
[[ -z $(git -C "$repo" status --porcelain -- browser dots dots-extra licenses os/setup rust packages) ]] ||
  echo "Aviso: hay cambios sin confirmar; se compila HEAD." >&2

mkdir -p "$work" "$dist"
if [[ ! -d $root ]]; then
  if [[ -n ${LIMINAL_BASE_ROOT:-} ]]; then
    fakeroot_ns cp -a --reflink=auto "$LIMINAL_BASE_ROOT" "$root"
  else
    echo ":: Descargando un Arch mínimo"
    mkdir -p "$root"/{etc,var/lib/pacman,var/cache/pacman/pkg}
    printf '[options]\nArchitecture = x86_64\nSigLevel = Required DatabaseOptional\nDisableSandbox\n[core]\nServer = %s\n[extra]\nServer = %s\n' \
      "$mirror" "$mirror" > "$work/pacman.conf"
    fakeroot_ns pacman -r "$root" --config "$work/pacman.conf" --gpgdir /etc/pacman.d/gnupg \
      --cachedir "$root/var/cache/pacman/pkg" -Sy --noconfirm base-devel
  fi
fi

echo ":: Preparando el Arch limpio"
in_root bash -euc '
  echo "Server = $1" > /etc/pacman.d/mirrorlist
  sed -i "s/^#*DisableSandbox.*/DisableSandbox/; s/^DownloadUser/#&/" /etc/pacman.conf
  grep -q ^DisableSandbox /etc/pacman.conf || sed -i "s/^\[options\]/&\nDisableSandbox/" /etc/pacman.conf
  [[ -d /etc/pacman.d/gnupg/private-keys-v1.d ]] || { pacman-key --init; pacman-key --populate; }
  id builder &>/dev/null || useradd -m builder
  # Se suma al makepkg.conf de Arch (x86-64 genérico): sin paquetes -debug y con más compresión.
  cat > /etc/makepkg.conf.d/liminal.conf <<C
OPTIONS+=(!debug)
COMPRESSZST=(zstd -c -T0 --ultra -20 -)
PACKAGER="Liminal OS <https://github.com/neronapier/hyperland-liminal>"
SRCDEST=/build/src
PKGDEST=/build/out
SRCPKGDEST=/build/out
C
  rm -rf /build/repo /build/out
  mkdir -p /build/{repo,src,out,logs}' _ "$mirror" >"$work/prepare.log" 2>&1 || { tail -30 "$work/prepare.log"; die "no se pudo preparar el Arch"; }

git -C "$repo" archive HEAD browser dots dots-extra licenses LICENSE os/setup rust packages | in_root tar -xf - -C /build/repo
epoch=$(git -C "$repo" log -1 --format=%ct)

in_root bash -euc '
  epoch=$1; shift
  cd /build/repo/packages
  mapfile -t deps < <(for p; do (source "$p/PKGBUILD"; printf "%s\n" "${makedepends[@]:-}"; [[ $p == liminal* ]] || printf "%s\n" "${depends[@]:-}"); done | grep . | sort -u)
  echo ":: Instalando dependencias de compilación"
  pacman -Syu --noconfirm --needed "${deps[@]}" >/build/logs/pacman.log 2>&1 || { tail -30 /build/logs/pacman.log; exit 1; }
  chown -R builder: /build
  pids=()
  for p; do
    echo ":: Compilando $p"
    # -d: las dependencias de liminal solo hacen falta al usarlo; las demás ya están instaladas.
    ( cd "$p"
      runuser -u builder -- env SOURCE_DATE_EPOCH="$epoch" MAKEFLAGS="-j$(nproc)" makepkg -d --noconfirm
      # La GPL y la LGPL piden ofrecer el código fuente junto al binario.
      [[ $p != @(bibata-modern-classic|breeze-plus|darkly|microtex|mpvpaper|quickshell|sddm) ]] || runuser -u builder -- makepkg -d --allsource --noconfirm
    ) >"/build/logs/$p.log" 2>&1 &
    pids+=($!)
  done
  failed=()
  for p; do wait "${pids[0]}" || failed+=("$p"); pids=("${pids[@]:1}"); done
  (( ${#failed[@]} == 0 )) || { for p in "${failed[@]}"; do echo "=== $p"; tail -40 "/build/logs/$p.log"; done; exit 1; }
  chmod -R a+rX /build/out /build/logs' _ "$epoch" "${pkgs[@]}"

# Un PKGBUILD puede dar varios paquetes.
for p in "${pkgs[@]}"; do
  mapfile -t names < <(bash -c 'source "$1"; printf "%s\n" "${pkgname[@]}"' _ "$here/$p/PKGBUILD")
  for n in "${names[@]}"; do rm -f "$dist/$n"-[0-9]*.tar.*; done
done
cp "$root"/build/out/* "$dist/"
( cd "$dist"; sha256sum -- *.tar.* > SHA256SUMS )
echo ":: Listo: $dist"
( cd "$dist"; du -ch --apparent-size -- *.pkg.tar.zst )
