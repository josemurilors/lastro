#!/usr/bin/env bash
# Testes de integração da API e do cliente do cofre, contra Postgres e OpenBao descartáveis.
# Argumentos extras vão para o cargo test (ex.: testes/api.sh -p lastro-api).
set -euo pipefail
cd "$(dirname "$0")/.."

pg=lastro-teste-api-pg-$$
bao=lastro-teste-api-bao-$$
tmp=$(mktemp -d)
trap 'docker rm -fv "$pg" "$bao" > /dev/null 2>&1 || true; rm -rf "$tmp"' EXIT
for s in postgres dono app copia; do printf 'teste-%s' "$s" > "$tmp/senha_$s"; done
openssl rand -hex 32 | tr -d '\n' > "$tmp/chave_unseal"
chmod 755 "$tmp"
chmod 644 "$tmp"/*

docker run -d --name "$pg" -p 127.0.0.1::5432 \
  -e POSTGRES_PASSWORD_FILE=/run/secrets/senha_postgres \
  -v "$tmp:/run/secrets:ro" \
  -v "$PWD/infra/postgres:/docker-entrypoint-initdb.d:ro" \
  -v "$PWD/migrations:/migrations:ro" \
  postgres:18.7 -c jit=off > /dev/null

docker run -d --name "$bao" --hostname openbao -p 127.0.0.1::8200 --user 100:1000 \
  --read-only --cap-drop ALL --tmpfs /tmp -e BAO_ADDR=http://127.0.0.1:8200 \
  -v /openbao/file -v /openbao/logs \
  -v "$tmp:/run/secrets:ro" \
  -v "$PWD/infra/openbao/config.hcl:/openbao/config/config.hcl:ro" \
  -v "$PWD/infra/openbao/politica-api.hcl:/openbao/politica-api.hcl:ro" \
  openbao/openbao:2.7.4 server > /dev/null

b() { docker exec -e BAO_TOKEN "$bao" bao "$@"; }
for _ in $(seq 60); do docker exec "$pg" pg_isready -q -h 127.0.0.1 -d lastro && break; sleep 1; done
# O banco `lastro` migrado vira o molde: cada teste clona o seu.
for m in migrations/*.sql; do
  docker exec "$pg" psql -XtAq -v ON_ERROR_STOP=1 -U lastro_dono -d lastro --single-transaction -f "/$m" > /dev/null
done

for _ in $(seq 30); do
  estado=0; b operator init -status > /dev/null 2>&1 || estado=$?
  [[ $estado != 1 ]] && break
  sleep 1
done
BAO_TOKEN=$(b operator init -recovery-shares=1 -recovery-threshold=1 | awk -F': ' '/^Initial Root Token:/ {printf "%s", $2}')
export BAO_TOKEN
for _ in $(seq 30); do b status > /dev/null 2>&1 && break; sleep 1; done
b secrets enable -path=segredos -version=2 kv > /dev/null
b auth enable approle > /dev/null
b policy write lastro-api /openbao/politica-api.hcl > /dev/null
b write auth/approle/role/lastro-api token_policies=lastro-api token_no_default_policy=true token_ttl=1h > /dev/null
b read -field=role_id auth/approle/role/lastro-api/role-id > "$tmp/role_id"
b write -f -field=secret_id auth/approle/role/lastro-api/secret-id > "$tmp/secret_id"
unset BAO_TOKEN

export TESTE_PG=$(docker port "$pg" 5432/tcp | head -1)
export TESTE_BAO=http://$(docker port "$bao" 8200/tcp | head -1)
export TESTE_BAO_DIR=$tmp
if [[ $# == 0 ]]; then set -- --workspace; fi
cargo test "$@" -- --include-ignored
