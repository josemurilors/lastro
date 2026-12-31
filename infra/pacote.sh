#!/usr/bin/env bash
# Leva conteúdo entre instalações em pastas de Markdown. Contrato em docs/pacote.md.
#   pacote.sh exportar "<grupo>" <pasta> [--com-restritos]
#   pacote.sh importar <pasta> [--aplicar] [--quem-ve todos|"<grupo>"] [--espaco ia] [--pular-barradas]
#   pacote.sh exportar-tudo <pasta> [--guardar N]
#   pacote.sh importar-tudo <pasta> --aplicar --quem-ve todos|"<grupo>"
#   pacote.sh agendar <pasta> --guardar N
set -euo pipefail
raiz=$(dirname "$(readlink -f "$0")")/..
raiz=$(realpath -- "$raiz")

rodar() {
  local pasta=$1 modo=$2
  shift 2
  [[ $pasta != *:* ]] || { echo "pacote: o caminho da pasta não pode ter ':'" >&2; return 1; }
  docker compose run --rm --no-deps -T --user "$(id -u):$(id -g)" -v "$pasta:/pacote:$modo" api pacote "$@"
}

aviso() {
  echo "A exportação guarda texto aberto e não substitui a cópia cifrada." >&2
}

falhar() { echo "pacote: $*" >&2; exit 1; }

nuvem() { rclone --ask-password=false "$@"; }

limpar_exportacoes() {
  local nomes=$1 nome
  local -a copias=()
  while IFS= read -r nome; do
    [[ $nome =~ ^lastro-[0-9]{8}T[0-9]{15}Z$ ]] || continue
    if [[ $remoto == sim ]]; then
      local marcador
      marcador=$(nuvem lsf --files-only "$prefixo$nome" --include /.concluida)
      [[ $marcador == .concluida ]] || continue
    else
      [[ -f $pasta/$nome/restritos.txt && ! -L $pasta/$nome ]] || continue
    fi
    copias+=("$nome")
  done < <(LC_ALL=C sort -r <<< "$nomes")
  for nome in "${copias[@]:guardar}"; do
    if [[ $remoto == sim ]]; then
      nuvem purge "$prefixo$nome"
    else
      rm -r -- "$pasta/$nome"
    fi
  done
}

exportar_tudo() {
  aviso
  umask 077
  local nome nomes
  nome=lastro-$(date -u +%Y%m%dT%H%M%S%NZ)
  if [[ $remoto == sim ]]; then
    temporaria=$(mktemp -d)
  else
    local pai
    pai=$(dirname -- "$pasta")
    if (( guardar )); then pai=$pasta; fi
    if [[ ${LASTRO_EXPORTACAO_AGENDADA:-} == 1 ]]; then
      [[ -d $pai ]] || falhar "pasta de destino indisponível: $pai"
    else
      mkdir -p -- "$pai"
    fi
    exec 9<"$pai"
    flock -n 9 || falhar "já há uma exportação neste destino"
    if (( ! guardar )) && [[ -e $pasta || -L $pasta ]]; then
      [[ -d $pasta && ! -L $pasta && -z $(find "$pasta" -mindepth 1 -print -quit) ]] ||
        falhar "a pasta de destino precisa estar vazia"
    fi
    temporaria=$(mktemp -d -- "$pai/.lastro-exportar.XXXXXXXX")
  fi
  trap 'rm -rf -- "$temporaria"' EXIT
  rodar "$temporaria" rw exportar-tudo /pacote
  [[ -d $temporaria/humanos && -d $temporaria/ia && -f $temporaria/restritos.txt ]] ||
    falhar "árvore exportada incompleta"
  find "$temporaria" -type f -exec cat -- {} + > /dev/null
  if [[ $remoto == sim ]]; then
    local envio="${prefixo}.$nome" destino="$prefixo$nome" existentes
    existentes=$(nuvem lsf --dirs-only --dir-slash=false "$pasta" 2>/dev/null) ||
      { nuvem mkdir "$pasta"; existentes=$(nuvem lsf --dirs-only --dir-slash=false "$pasta"); }
    if [[ $'\n'$existentes$'\n' == *$'\n'"$nome"$'\n'* || $'\n'$existentes$'\n' == *$'\n'".$nome"$'\n'* ]]; then
      falhar "a versão remota já existe"
    fi
    if ! nuvem copy "$temporaria" "$envio" --create-empty-src-dirs ||
       ! nuvem check "$temporaria" "$envio" --download; then
      nuvem purge "$envio" || true
      falhar "falha na conferência do envio remoto"
    fi
    if ! nuvem moveto "$envio" "$destino" ||
       ! nuvem check "$temporaria" "$destino" --download ||
       ! printf '%s\n' "$nome" > "$temporaria/.concluida" ||
       ! nuvem copyto "$temporaria/.concluida" "$destino/.concluida"; then
      nuvem purge "$envio" || true
      nuvem purge "$destino" || true
      falhar "falha na publicação remota"
    fi
    nomes=$(nuvem lsf --dirs-only --dir-slash=false "$pasta")
    limpar_exportacoes "$nomes"
  elif (( guardar )); then
    mv -T -- "$temporaria" "$pasta/$nome"
    nomes=$(find "$pasta" -mindepth 1 -maxdepth 1 -type d -name 'lastro-*' -printf '%f\n')
    limpar_exportacoes "$nomes"
  else
    mv -T -- "$temporaria" "$pasta"
  fi
}

agendar() {
  aviso
  if [[ $remoto == nao && ! -d $pasta ]]; then
    falhar "pasta de destino indisponível: $pasta"
  fi
  local unidades=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
  local caminho="$raiz/infra/pacote.sh"
  local executaveis binario valor
  binario=$(command -v docker) || falhar "docker não encontrado"
  executaveis=$(dirname "$binario")
  if [[ $remoto == sim ]]; then
    binario=$(command -v rclone) || falhar "rclone não encontrado"
    executaveis+=:$(dirname "$binario")
  fi
  for valor in "$caminho" "$pasta" "$executaveis"; do
    [[ $valor != *[\"%\\\$]* && $valor != *[[:cntrl:]]* ]] ||
      falhar "o caminho tem caractere que o agendamento não aceita"
  done
  mkdir -p "$unidades"
  cat > "$unidades/lastro-exportar.service" << FIM
[Unit]
Description=Lastro: exportação em Markdown

[Service]
Type=oneshot
Environment=LASTRO_EXPORTACAO_AGENDADA=1
Environment="PATH=$executaveis:/usr/local/bin:/usr/bin:/bin"
ExecStart="$caminho" exportar-tudo "$pasta" --guardar $guardar
FIM
  cat > "$unidades/lastro-exportar.timer" << FIM
[Unit]
Description=Lastro: exportação diária em Markdown

[Timer]
OnCalendar=daily
Persistent=true
RandomizedDelaySec=15min

[Install]
WantedBy=timers.target
FIM
  systemctl --user daemon-reload
  systemctl --user enable --now lastro-exportar.timer
  echo "Exportação diária ligada. Sem sessão aberta, só roda com: loginctl enable-linger"
}
uso='uso: pacote.sh exportar "<grupo>" <pasta> [--com-restritos] | exportar-tudo <pasta> [--guardar N] | agendar <pasta> --guardar N | importar-tudo <pasta> --aplicar --quem-ve <quem> | importar <pasta> [--aplicar] [--quem-ve <quem>] [--espaco ia] [--pular-barradas]'
case ${1-} in
  exportar-tudo|agendar)
    [[ $# == 2 || $# == 4 ]] || falhar "$uso"
    pasta=$2 guardar=0 remoto=nao
    [[ -n $pasta ]] || falhar "$uso"
    if [[ $# == 4 ]]; then
      [[ $3 == --guardar && $4 =~ ^[1-9][0-9]{0,8}$ ]] || falhar "$uso"
      guardar=$4
    fi
    if [[ $pasta == *:* && $pasta != /* && ${pasta%%:*} != */* ]]; then
      (( guardar )) || falhar "destino rclone exige --guardar N"
      [[ $pasta != -* ]] || falhar "$uso"
      remoto=sim
      pasta=${pasta%/}
      prefixo=$pasta
      [[ $pasta == *: ]] || prefixo+=/
    else
      [[ $pasta != *:* ]] || falhar "o caminho da pasta não pode ter ':'"
      pasta=$(realpath -ms -- "$pasta")
    fi
    cd "$raiz"
    if [[ $1 == agendar ]]; then
      (( guardar )) || falhar "$uso"
      agendar
    else
      exportar_tudo
    fi
    exit
    ;;
  importar-tudo)
    [[ $# == 5 && $3 == --aplicar && $4 == --quem-ve ]] || falhar "$uso"
    pasta=$2 argumentos=(importar-tudo /pacote "${@:3}") modo=ro
    [[ -d $pasta ]] || falhar "a pasta não existe"
    ;;
  exportar)
    [[ $# -ge 3 ]] || { echo "$uso" >&2; exit 2; }
    pasta=$3 argumentos=(exportar "$2" /pacote "${@:4}") modo=rw
    mkdir -p -- "$pasta"
    ;;
  importar)
    [[ $# -ge 2 ]] || { echo "$uso" >&2; exit 2; }
    pasta=$2 argumentos=(importar /pacote "${@:3}") modo=ro
    [[ -d $pasta ]] || { echo "pacote: a pasta não existe" >&2; exit 1; }
    ;;
  *)
    echo "$uso" >&2
    exit 2
    ;;
esac
pasta=$(realpath -- "$pasta")
cd "$raiz"
# Com o usuário de quem chama, para os arquivos exportados serem dele.
rodar "$pasta" "$modo" "${argumentos[@]}"
