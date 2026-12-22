#!/usr/bin/env bash
# Instala hyperland-liminal en Arch Linux con sus propios paquetes ya compilados y los repos oficiales.
# Uso (bash, zsh y fish): bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
# Las opciones de «liminal install» van al final:  -- --core
# LIMINAL_RELEASE_URL: otra URL o una carpeta local con SHA256SUMS y los paquetes.
set -euo pipefail

die() { echo "Error: $*" >&2; exit 1; }

main() {
  local url=${LIMINAL_RELEASE_URL:-https://github.com/neronapier/hyperland-liminal/releases/latest/download}
  local id files

  (( EUID != 0 )) || die "no lo ejecutes como root ni con sudo"
  [[ $(uname -m) == x86_64 ]] || die "solo hay paquetes para x86_64"
  id=$(. /etc/os-release && echo " $ID ${ID_LIKE:-} ")
  [[ $id == *" arch "* ]] && command -v pacman >/dev/null || die "este instalador es solo para Arch Linux"
  command -v sudo >/dev/null || die "falta sudo"

  [[ ! -d $url ]] || url="file://$(realpath "$url")"
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  cd "$tmp"

  echo ":: Descargando los paquetes"
  curl -fsSL --retry 3 -o lista "$url/SHA256SUMS" || die "no se pudo descargar $url/SHA256SUMS"
  # Solo nombres de paquete sin rutas: la lista también incluye el código fuente.
  grep -E '^[0-9a-f]{64}  [A-Za-z0-9][A-Za-z0-9._+-]*\.pkg\.tar\.zst$' lista > SHA256SUMS || die "la lista de paquetes no es válida"
  mapfile -t files < <(cut -c67- SHA256SUMS)
  curl -f#L --retry 3 --remote-name-all "${files[@]/#/$url/}" || die "no se pudieron descargar los paquetes"
  sha256sum --quiet -c SHA256SUMS || die "los paquetes no coinciden con SHA256SUMS; no se ha instalado nada"
  chmod 755 "$tmp"

  echo ":: Actualizando el sistema (Arch no admite instalaciones parciales)"
  sudo pacman -Syu --needed || die "no se pudo actualizar el sistema; no se ha instalado nada"
  echo ":: Instalando hyperland-liminal (si pregunta por paquetes antiguos en conflicto, responde que sí)"
  sudo pacman -U --needed "${files[@]/#/$tmp/}" || die "pacman no completó la instalación; no se ha cambiado tu configuración"

  # Repetir el instalador sin opciones actualiza y conserva los archivos que hayas cambiado.
  if (( $# == 0 )) && [[ -f ${XDG_CONFIG_HOME:-$HOME/.config}/illogical-impulse/installed_true && -f ${XDG_STATE_HOME:-$HOME/.local/state}/hyperland-liminal/installed ]]; then
    liminal update || die "los paquetes están actualizados, pero no la configuración; repítelo con: liminal update"
    return
  fi
  liminal install "$@" || die "los paquetes están instalados, pero falló la configuración; repítela con: liminal install"
}

# En una función: si la descarga del script se corta, no se ejecuta nada.
main "$@"
