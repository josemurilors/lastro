#!/usr/bin/env bash
# Leva conteúdo entre instalações em pastas de Markdown. Contrato em docs/pacote.md.
#   pacote.sh exportar "<grupo>" <pasta> [--com-restritos]
#   pacote.sh importar <pasta> [--aplicar] [--quem-ve todos|"<grupo>"] [--espaco ia] [--pular-barradas]
set -euo pipefail
uso='uso: pacote.sh exportar "<grupo>" <pasta> [--com-restritos] | importar <pasta> [--aplicar] [--quem-ve <quem>] [--espaco ia] [--pular-barradas]'
case ${1-} in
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
[[ $pasta != *:* ]] || { echo "pacote: o caminho da pasta não pode ter ':'" >&2; exit 1; }
cd "$(dirname "$(readlink -f "$0")")/.."
# Com o usuário de quem chama, para os arquivos exportados serem dele.
exec docker compose run --rm --no-deps -T --user "$(id -u):$(id -g)" -v "$pasta:/pacote:$modo" api pacote "${argumentos[@]}"
