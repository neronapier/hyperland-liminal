#!/usr/bin/env bash
# Compila todos los paquetes en un Arch limpio, sin root, y los deja en packages/dist/ con SHA256SUMS.
# Uso: packages/build.sh [paquete...]      Necesita pacman, unshare y un rango en /etc/subuid y /etc/subgid.
#      packages/build.sh --repo <huella>  Con lo que hay en dist/, prepara en dist/repo/ el repositorio firmado con esa clave.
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

# make_repo <huella>: lo que se sube al servidor. La clave privada solo la toca gpg, que pide su contraseña.
make_repo() {
  local key=$1 out=$dist/repo/x86_64 keys=$here/liminal-keyring home f n names
  [[ $key =~ ^[0-9A-F]{40}$ ]] || die "la clave se indica con su huella completa, sin espacios"
  grep -qx "$key:4:" "$keys/liminal-trusted" 2>/dev/null || die "liminal-keyring no trae esa clave (docs/repositorio.md)"
  compgen -G "$dist/liminal-keyring-*.pkg.tar.zst" >/dev/null || die "falta liminal-keyring en dist: compílalo antes"
  # Va delante de Arch: un paquete ya retirado de packages/ que siguiera en dist taparía el suyo para siempre.
  names=$(for f in "$here"/*/PKGBUILD; do bash -c 'source "$1"; printf "%s\n" "${pkgname[@]}"' _ "$f"; done)
  for f in "$dist"/*.pkg.tar.zst; do
    n=$(bsdtar -xOf "$f" .PKGINFO | sed -n 's/^pkgname = //p')
    grep -qxF -- "$n" <<<"$names" || die "$n no está en packages/: borra ${f##*/} de dist (docs/repositorio.md)"
  done
  rm -rf "$out"; mkdir -p "$out"
  cp "$dist"/*.pkg.tar.zst "$out/"
  for f in "$out"/*.pkg.tar.zst; do gpg --local-user "$key" --detach-sign --no-armor "$f"; done
  repo-add --quiet --sign --key "$key" "$out/liminal.db.tar.gz" "$out"/*.pkg.tar.zst
  # Son enlaces, y no todos los servidores los siguen.
  for f in db files; do
    cp --remove-destination "$out/liminal.$f.tar.gz" "$out/liminal.$f"
    cp --remove-destination "$out/liminal.$f.tar.gz.sig" "$out/liminal.$f.sig"
  done
  rm -f "$out"/*.old "$out"/*.old.sig
  # Como lo verá un equipo que solo tiene la clave pública del paquete.
  home=$(mktemp -d); trap 'rm -rf "$home"' RETURN
  gpg --homedir "$home" --quiet --import "$keys/liminal.gpg"
  for f in "$out"/*.sig; do gpg --homedir "$home" --quiet --verify "$f" "${f%.sig}" 2>/dev/null || die "firma no válida: $f"; done
  echo ":: Repositorio firmado y comprobado: $out"
}

(( EUID != 0 )) || die "no lo ejecutes como root"
if [[ ${1:-} == --repo ]]; then make_repo "${2:-}"; exit; fi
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
      # La licencia GPL/LGPL pide ofrecer el código fuente junto al binario.
      [[ $p != @(darkly|breeze-plus|mpvpaper|quickshell|sddm) ]] || runuser -u builder -- makepkg -d --allsource --noconfirm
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
