#!/usr/bin/env bash
# Cria ou troca a conta local: infra/conta-local.sh <login>. A senha é pedida sem eco.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# == 1 ]] || { echo "uso: $0 <login>" >&2; exit 1; }
[[ -d segredos ]] || { echo "rode infra/preparar.sh antes" >&2; exit 1; }

read -rsp "Senha da conta local (12 ou mais): " senha; echo >&2
read -rsp "Repita: " repetida; echo >&2
[[ $senha == "$repetida" ]] || { echo "as senhas não conferem" >&2; exit 1; }

linhas=$(printf '%s\n' "$senha" | docker compose run --rm --no-deps -T api conta-local "$1")
printf '%s\n' "$linhas" > segredos/conta_local
# A API lê o arquivo só ao subir.
if [[ -n $(docker compose ps -q --status running api) ]]; then docker compose restart api; fi
