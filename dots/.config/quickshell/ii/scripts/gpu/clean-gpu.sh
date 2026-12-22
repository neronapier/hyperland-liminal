#!/usr/bin/env bash
# Libera la VRAM cerrando (SIGTERM) los procesos de IA locales. Lo usa el botón «Limpiar GPU» de la barra.
# Solo cierra programas de IA conocidos, por ejecutable: servidores LLM, y Python cuando lo que
# ejecuta es vLLM, SGLang, KoboldCpp, ComfyUI o Whisper. Un python cualquiera (entrenamientos) no se toca.
set -uo pipefail

EXES='^(llama-server|llama-cli|ollama|koboldcpp.*|whisper-(cli|server)|(vllm|sglang)(::.*)?)$'
MODULOS='^((vllm|sglang|koboldcpp|whisper)(\.[a-z0-9_.]+)?|comfyui.*)$'

vram() { nvidia-smi --query-gpu=memory.used -i 0 --format=csv,noheader,nounits | head -1; }
avisar() { notify-send -a "Limpiar GPU" -i "$1" "$2" "$3"; echo "$2: $3"; }

pids_ia() {
  local pid exe que i; local -a cmd
  for pid in $(nvidia-smi --query-compute-apps=pid --format=csv,noheader | sort -u); do
    [[ -r /proc/$pid/cmdline && -O /proc/$pid ]] || continue
    mapfile -d '' -t cmd < "/proc/$pid/cmdline"
    exe=${cmd[0]##*/}
    if [[ ${exe,,} =~ $EXES ]]; then echo "$pid"; continue; fi
    [[ $exe =~ ^python[0-9.]*$ ]] || continue
    # Lo que ejecuta python: módulo (-m x) o nombre del script, nunca sus argumentos
    que=""
    for ((i = 1; i < ${#cmd[@]}; i++)); do
      case ${cmd[i]} in
        -m) que=${cmd[i+1]:-}; break ;;
        -*) ;;
        *) que=${cmd[i]##*/}
           # «python main.py» de ComfyUI: cuenta la carpeta que lo contiene
           if [[ $que == main.py ]]; then
             [[ ${cmd[i]} == */* ]] && que=$(basename "$(dirname "${cmd[i]}")") || que=$(basename "$(readlink "/proc/$pid/cwd")")
           fi
           break ;;
      esac
    done
    [[ ${que,,} =~ $MODULOS ]] && echo "$pid"
  done
}

if ! antes=$(vram) || [[ ! $antes =~ ^[0-9]+$ ]]; then
  avisar dialog-error "No se pudo limpiar la GPU" "nvidia-smi no responde"
  exit 1
fi

mapfile -t pids < <(pids_ia)
if (( ${#pids[@]} == 0 )); then
  avisar dialog-information "GPU sin IA cargada" "No había nada que limpiar"
  exit 0
fi

kill -TERM "${pids[@]}" 2>/dev/null

# Espera hasta 10 s a que los procesos originales suelten la GPU.
for _ in {1..40}; do
  vivos=()
  for pid in "${pids[@]}"; do [[ -d /proc/$pid ]] && vivos+=("$pid"); done
  (( ${#vivos[@]} == 0 )) && break
  sleep 0.25
done
sleep 0.5

despues=$(vram)
detalle=$(LC_ALL=C awk -v a="$antes" -v d="$despues" 'BEGIN{l=a-d; if(l<0)l=0; printf "%.1f GB liberados, %.1f GB en uso", l/1024, d/1024}')
if (( ${#vivos[@]} )); then
  avisar dialog-warning "Limpieza incompleta" "$detalle. Siguen activos: ${vivos[*]}"
  exit 1
fi
avisar dialog-information "GPU limpia" "$detalle"
