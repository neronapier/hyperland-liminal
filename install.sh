#!/usr/bin/env bash
# Instala Umbra en Arch Linux con sus propios paquetes ya compilados y los repos oficiales.
# Uso (bash, zsh y fish): bash -c "$(curl -fsSL https://raw.githubusercontent.com/neronapier/hyperland-liminal/main/install.sh)"
# Las opciones de «liminal install» van al final:  -- --core
# LIMINAL_RELEASE_URL: otra URL o una carpeta local con SHA256SUMS y los paquetes.
set -euo pipefail

die() { echo "Error: $*" >&2; exit 1; }

main() {
  local url=${LIMINAL_RELEASE_URL:-https://github.com/neronapier/hyperland-liminal/releases/latest/download}
  local repo=hyperland-liminal id files=() extra=()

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
  # Reintenta también si la conexión se corta a medias, y abandona si se queda parada.
  local curl=(curl -fL --retry 3 --retry-all-errors --connect-timeout 10 --speed-limit 1 --speed-time 15)
  "${curl[@]}" -sS -o lista "$url/SHA256SUMS" || die "no se pudo descargar $url/SHA256SUMS"
  # Solo nombres de paquete sin rutas: la lista también incluye el código fuente.
  grep -E '^[0-9a-f]{64}  [A-Za-z0-9][A-Za-z0-9._+-]*\.pkg\.tar\.zst$' lista > paquetes || die "la lista de paquetes no es válida"
  # De todos los publicados, liminal y los que pide: los de Liminal OS y los controladores de NVIDIA no hacen falta aquí.
  local -A published=()
  local pending=(liminal) next name file
  while read -r _ file; do
    name=${file%-*-*-*} # nombre-versión-revisión-arquitectura
    [[ -z ${published[$name]:-} ]] || die "la lista tiene dos versiones de $name"
    published[$name]=$file
  done < paquetes
  while (( ${#pending[@]} )); do
    next=()
    for name in "${pending[@]}"; do
      [[ -n $name && -n ${published[$name]:-} ]] || continue
      files+=("${published[$name]}"); next+=("${published[$name]}")
      unset "published[$name]"
    done
    pending=()
    (( ${#next[@]} )) || break
    "${curl[@]}" -Z --fail-early --remote-name-all "${next[@]/#/$url/}" || die "no se pudieron descargar los paquetes; no se ha instalado nada"
    for file in "${next[@]}"; do grep -F "  $file" paquetes; done > SHA256SUMS
    sha256sum --quiet --strict -c SHA256SUMS || die "los paquetes no coinciden con SHA256SUMS; no se ha instalado nada"
    for file in "${next[@]}"; do
      mapfile -t -O "${#pending[@]}" pending < <(bsdtar -xOqf "$file" .PKGINFO | sed -n 's/^depend = \([A-Za-z0-9@._+-]*\).*/\1/p')
    done
  done
  (( ${#files[@]} )) || die "la lista no incluye el paquete liminal"

  # Los paquetes propios forman un repositorio temporal: así pacman actualiza el sistema e instala todo en una sola
  # operación, y lo descarga entero antes de cambiar nada. Tu /etc/pacman.conf se lee, pero no se modifica.
  repo-add -q "$tmp/$repo.db.tar.gz" "${files[@]/#/$tmp/}" >/dev/null || die "no se pudo preparar el repositorio temporal; no se ha instalado nada"
  cat > pacman.conf <<EOF
[$repo]
SigLevel = Optional TrustAll
Server = file://$tmp
[options]
Include = /etc/pacman.conf
EOF
  chmod 755 "$tmp"
  # Sin ningún JACK instalado pacman preguntaría cuál usar; este es el de PipeWire, el sonido del escritorio.
  pacman -T jack >/dev/null 2>&1 || extra=(pipewire-jack)

  echo ":: Actualizando el sistema e instalando Umbra (Arch no admite instalaciones parciales)"
  echo "   Si pregunta por sustituir paquetes antiguos illogical-impulse, responde que sí."
  # shellcheck disable=SC2016 # se expande en el sh de root
  sudo sh -c '
    conf=$1 db=$2; shift 2
    log=$(pacman-conf LogFile); antes=$(wc -c < "$log") || antes=0
    trap : INT
    pacman --config "$conf" -Syu --needed "$@"; r=$?
    rm -f "$db" "$db.sig"
    if [ $r -eq 0 ]; then
      [ $# -lt 2 ] || pacman -D --asdeps pipewire-jack >/dev/null
      exit 0
    fi
    # Si falló cuando ya estaba cambiando paquetes, puede haber quedado alguno incompleto o faltar el núcleo en /boot.
    nuevo=$(tail -c "+$((antes + 1))" "$log")
    case $nuevo in *"transaction started"*)
      rotos=$(printf "%s\n" "$nuevo" | sed -n "s/.*problem occurred while [a-z]* //p" | sort -u | tr "\n" " ")
      echo "ATENCIÓN: la actualización del sistema quedó a medias. NO REINICIES todavía: corrige el error de arriba y ejecuta" >&2
      echo "  sudo pacman -Syu $rotos" >&2 ;;
    esac
    exit $r' sh "$tmp/pacman.conf" "$(pacman-conf DBPath)/sync/$repo.db" "$repo/liminal" "${extra[@]}" ||
    die "pacman no completó la instalación; no se ha cambiado tu configuración. Después puedes repetir el instalador"

  # Repetir el instalador sin opciones actualiza y conserva los archivos que hayas cambiado.
  if (( $# == 0 )) && [[ -f ${XDG_CONFIG_HOME:-$HOME/.config}/illogical-impulse/installed_true && -f ${XDG_STATE_HOME:-$HOME/.local/state}/hyperland-liminal/installed ]]; then
    liminal update || die "los paquetes están actualizados, pero no la configuración; repítelo con: liminal update"
    return
  fi
  liminal install "$@" || die "los paquetes están instalados, pero falló la configuración; repítela con: liminal install"
}

# En una función: si la descarga del script se corta, no se ejecuta nada.
main "$@"
