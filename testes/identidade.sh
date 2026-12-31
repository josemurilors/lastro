#!/usr/bin/env bash
# docs/identidade.md, entrega 1, numa instalação descartável: do zero por infra/instalar.sh, sem
# login, recusas de subida e a instalação antiga em HTTPS. CAPTURAS=pasta guarda as imagens.
# Requisitos: npm ci em web/ e o Chromium do Playwright. Constrói a imagem com etiqueta própria.
set -euo pipefail
cd "$(dirname "$0")/.."
raiz=$PWD
CAPTURAS=$(realpath -m "${CAPTURAS:-$raiz/target/telas}")
mkdir -p "$CAPTURAS"
tmp=$(mktemp -d)
export COMPOSE_PROJECT_NAME=${COMPOSE_PROJECT_NAME:-lastro-t-identidade} COMPOSE_FILE=docker-compose.yml:portas.yml
# A etiqueta segue o projeto: duas rodadas não trocam a imagem uma da outra.
export LASTRO_IMAGEM=lastro:teste-${COMPOSE_PROJECT_NAME#lastro-t-}
unset COMPOSE_PROFILES ENDERECO_BIND LASTRO_HOST LASTRO_TLS AUTH_MODE
HTTP=${IDENTIDADE_HTTP:-18090} HTTPS=${IDENTIDADE_HTTPS:-18453}
limpar() {
  (cd "$tmp" && COMPOSE_PROFILES=cofre docker compose down -v --remove-orphans > /dev/null 2>&1) || true
  docker image rm "$LASTRO_IMAGEM" > /dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap limpar EXIT
falha() { echo "FALHOU $*" >&2; exit 1; }
ok() { echo "ok   $*"; }

git ls-files -zco --exclude-standard | tar --null -T - -c | tar -x -C "$tmp"
cd "$tmp"
# As portas ficam em 127.0.0.1 mesmo quando o teste finge outro ENDERECO_BIND.
printf 'services:\n  caddy:\n    ports: !override ["127.0.0.1:%s:80", "127.0.0.1:%s:443"]\n' "$HTTP" "$HTTPS" > portas.yml
SENHA=$(openssl rand -hex 16)
export SENHA LOGIN=dona CAPTURAS
navegador() { (cd "$raiz/web" && URL=$2 node e2e/roteiro.mjs "$1"); }
no_ar() {
  for _ in $(seq 60); do
    curl -ksf "$1/healthz" > /dev/null && { sleep 5; return; }
    sleep 1
  done
  docker compose logs --tail 30 >&2
  falha "não respondeu em $1"
}

saida=$(infra/instalar.sh 2>&1) || { echo "$saida" >&2; falha "instalar.sh"; }
[[ $saida == *"Lastro no ar: http://localhost"* ]] || falha "endereço anunciado: $saida"
URL=http://localhost:$HTTP
no_ar "$URL"
ok "infra/instalar.sh do zero: http://localhost, sem .env prévio e sem certificado"

# O código só existe fora de loopback, e só no log.
docker compose logs api | grep -q 'código de instalação' && falha "código impresso em loopback"
LASTRO_HOST=casa.exemplo LASTRO_TLS=sim timeout 15 docker compose run --rm --no-deps -T \
  --name "$COMPOSE_PROJECT_NAME-codigo" api servir > codigo.log 2>&1 || true
docker rm -f "$COMPOSE_PROJECT_NAME-codigo" > /dev/null 2>&1 || true
grep -q 'código de instalação.*: [0-9a-f]\{16\}$' codigo.log || falha "sem código fora de loopback"
ok "código de instalação no log só fora de loopback"

recusa() { # esperado var=valor...
  local esperado=$1 saida
  shift
  saida=$(env "$@" timeout 30 docker compose run --rm --no-deps -T api servir 2>&1) && falha "subiu com $*"
  [[ $saida == *"$esperado"* ]] || falha "$*: $saida"
}
for bind in 0.0.0.0 192.168.1.10 100.64.0.1; do
  recusa "AUTH_MODE=none só vale" ENDERECO_BIND=$bind AUTH_MODE=none LASTRO_TLS=sim
  recusa "LASTRO_TLS=nao só vale" ENDERECO_BIND=$bind
done
recusa "AUTH_MODE=none só vale" LASTRO_HOST=lastro.exemplo.com AUTH_MODE=none LASTRO_TLS=sim
recusa "exige LDAP_URL" AUTH_MODE=ldap
recusa "desconhecido" AUTH_MODE=aberto
ok "não sobe: none ou HTTP fora de loopback, ldap sem AD, modo desconhecido"

navegador novo "$URL"

sed -i '$a AUTH_MODE=none' .env
docker compose up -d > /dev/null 2>&1
no_ar "$URL"
pedir() { curl -s -D - -o /dev/null -X POST "$URL/api/sessao/aberta" "$@"; }
r=$(pedir -H "Host: localhost:$HTTP" -H "Origin: http://localhost:3000")
[[ $r == *" 403 "* && $r != *[Ss]et-[Cc]ookie* ]] || falha "outra origem: $r"
r=$(pedir -H "Host: mal.exemplo" -H "Origin: http://mal.exemplo")
[[ $r != *[Ss]et-[Cc]ookie* ]] || falha "outro Host: $r"
r=$(pedir -H "Host: localhost:$HTTP" -H "Origin: $URL")
[[ $r == *" 200 "* && $r == *[Ss]et-[Cc]ookie* ]] || falha "a própria página: $r"
ok "outra origem e outro Host não abrem sessão"
navegador aberto "$URL"

# Instalação de antes: .env sem as variáveis novas continua em HTTPS, no mesmo endereço.
docker compose down -v > /dev/null 2>&1
rm -rf segredos
printf 'COMPOSE_PROFILES=\n' > .env
cp .env env.antes
infra/preparar.sh
printf '%s\n%s\n' "$SENHA" "$SENHA" | infra/conta-local.sh plantao > /dev/null 2>&1
infra/instalar.sh > instalar.log 2>&1 || { cat instalar.log >&2; falha "instalar.sh sobre instalação"; }
cmp -s .env env.antes || falha "o .env de quem já tinha mudou"
grep -q 'Lastro no ar: https://lastro.localhost' instalar.log || falha "endereço: $(cat instalar.log)"
URL=https://lastro.localhost:$HTTPS
no_ar "$URL"
r=$(curl -sk -D - -o /dev/null -H 'content-type: application/json' \
  -d "{\"login\":\"plantao\",\"senha\":\"$SENHA\"}" "$URL/api/sessao/local")
[[ $r == *" 200 "* && $r == *[Ss]trict-[Tt]ransport* && $r == *"__Host-sessao="*"; Secure"* ]] ||
  falha "entrada antiga: $r"
[[ $(curl -sk "$URL/api/config") == *'"primeiro_acesso":false'* ]] || falha "primeiro acesso aberto na instalação antiga"
ok "instalação de antes: mesma entrada, HTTPS, cookie __Host-, sem primeiro acesso"

[[ $(docker compose logs --no-color) != *"$SENHA"* ]] || falha "senha nos logs"
ok "logs sem senha"
