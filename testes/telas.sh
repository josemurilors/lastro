#!/usr/bin/env bash
# Roteiro das telas no navegador, numa instalação descartável: outro projeto do Compose, outras
# portas e segredos próprios, tudo apagado no fim. CAPTURAS=pasta guarda as imagens.
# Requisitos: imagem construída (docker compose build), npm ci em web/ e o Chromium do Playwright.
set -euo pipefail
cd "$(dirname "$0")/.."
raiz=$PWD
CAPTURAS=$(realpath -m "${CAPTURAS:-$raiz/target/telas}")
mkdir -p "$CAPTURAS"
tmp=$(mktemp -d)
export COMPOSE_PROJECT_NAME=lastro-telas COMPOSE_FILE=docker-compose.yml:portas.yml COMPOSE_PROFILES=
limpar() {
  (cd "$tmp" && COMPOSE_PROFILES=cofre docker compose down -v --remove-orphans > /dev/null 2>&1) || true
  rm -rf "$tmp"
}
trap limpar EXIT

cp -r docker-compose.yml Caddyfile infra "$tmp/"
cd "$tmp"
printf 'services:\n  caddy:\n    ports: !override ["127.0.0.1:18080:80", "127.0.0.1:18443:443"]\n' > portas.yml
infra/preparar.sh
SENHA=$(openssl rand -hex 16)
printf '%s\n%s\n' "$SENHA" "$SENHA" | infra/conta-local.sh plantao > /dev/null 2>&1
export SENHA LOGIN=plantao URL=https://lastro.localhost:18443 CAPTURAS

subir() {
  docker compose up -d --no-build > /dev/null 2> "$tmp/subir.log" || { cat "$tmp/subir.log" >&2; return 1; }
  for _ in $(seq 60); do
    # O Chromium aborta pedidos (ERR_NETWORK_CHANGED) enquanto o Docker ainda mexe nas redes.
    curl -ksf "$URL/healthz" > /dev/null && { sleep 5; return; }
    sleep 1
  done
  docker compose logs --tail 30 >&2
  return 1
}
navegador() { (cd "$raiz/web" && node e2e/roteiro.mjs "$1"); }

subir
docker compose exec -T postgres psql -qv ON_ERROR_STOP=1 -U postgres -d lastro < "$raiz/web/e2e/dados.sql" > /dev/null
navegador sem-cofre
export COMPOSE_PROFILES=cofre
subir
infra/iniciar-cofre.sh > /dev/null
navegador completo
navegador teclado
