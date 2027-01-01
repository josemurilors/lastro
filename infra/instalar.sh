#!/usr/bin/env bash
# Prepara e sobe tudo: infra/instalar.sh. Instalação nova atende em http://localhost, sem
# certificado; numa que já existe, o .env e o endereço não mudam.
set -euo pipefail
cd "$(dirname "$0")/.."

# Nova = sem .env e sem segredos gerados.
if [[ ! -e .env && ! -s segredos/senha_postgres ]]; then
  printf '%s\n' ENDERECO_BIND=127.0.0.1 LASTRO_HOST=localhost LASTRO_TLS=nao COMPOSE_PROFILES=cofre > .env
fi
infra/preparar.sh
docker compose up -d --build
if [[ -n $(docker compose ps -q openbao) ]]; then infra/iniciar-cofre.sh; fi
servicos=$(docker compose config --services)
if grep -qx executor <<< "$servicos"; then infra/acessos.sh; fi

for _ in $(seq 60); do
  id=$(docker compose ps -q api)
  [[ $(docker inspect -f '{{.State.Health.Status}}' "$id") == healthy ]] && break
  sleep 2
done
if [[ $(docker inspect -f '{{.State.Health.Status}}' "$id") != healthy ]]; then
  docker compose logs --tail 20 api >&2
  exit 1
fi
valor() { docker compose exec -T api printenv "$1"; }
esquema=https
[[ $(valor LASTRO_TLS) == nao ]] && esquema=http
echo
echo "Lastro no ar: $esquema://$(valor LASTRO_HOST)"
docker compose logs api 2>&1 | grep 'código de instalação' | tail -1 || true
