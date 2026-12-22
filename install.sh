#!/usr/bin/env bash
# Descarga (o actualiza) hyperland-liminal y ejecuta el instalador.
# Uso (bash, zsh y fish): bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
# Con opciones de ./setup install, al final:  -- --core --skip-sysupdate
set -euo pipefail

REPO="https://github.com/neronapier/hyperland-liminal.git"
DIR="${LIMINAL_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/hyperland-liminal}"

die() { echo "Error: $*" >&2; exit 1; }

(( EUID != 0 )) || die "no lo ejecutes como root ni con sudo"
command -v pacman >/dev/null || die "este instalador rápido es solo para Arch y derivadas"
command -v git >/dev/null || sudo pacman -S --needed git

if [[ -d $DIR/.git ]]; then
  [[ $(git -C "$DIR" config --get remote.origin.url) == "$REPO" ]] || die "$DIR es otro repositorio"
  git -C "$DIR" pull --ff-only
elif [[ -e $DIR ]]; then
  die "$DIR ya existe y no es un repositorio"
else
  git clone --depth 1 "$REPO" "$DIR"
fi

cd "$DIR"
exec ./setup install "$@"
