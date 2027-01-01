#!/usr/bin/env bash
# Prepara o banco para o executor (perfil `acessos`): cria o papel que falta em instalação antiga,
# grava a senha e concede o que a migração não pôde. Pode rodar de novo.
set -euo pipefail
cd "$(dirname "$0")/.."

[[ -s segredos/senha_executor ]] || { echo "falta segredos/senha_executor; rode infra/preparar.sh" >&2; exit 1; }
docker compose up -d --wait postgres > /dev/null 2>&1
# A senha vai por stdin (printf é interno do bash): não vira argumento de processo.
{
  printf "\\\\set senha '%s'\n" "$(< segredos/senha_executor)"
  cat <<'SQL'
SELECT 'CREATE ROLE lastro_executor LOGIN' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'lastro_executor') \gexec
ALTER ROLE lastro_executor LOGIN PASSWORD :'senha';
SELECT 'SELECT acessos_conceder()' WHERE to_regprocedure('acessos_conceder()') IS NOT NULL \gexec
SQL
} | docker compose exec -T postgres psql -XAtq -v ON_ERROR_STOP=1 -U postgres -d lastro > /dev/null
