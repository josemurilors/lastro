#!/usr/bin/env bash
# Testa o config.hcl e a política num OpenBao descartável: auditoria, rotação automática e reabertura.
set -euo pipefail
cd "$(dirname "$0")/.."

nome=lastro-teste-cofre-$$
tmp=$(mktemp -d)
trap 'docker rm -fv "$nome" > /dev/null 2>&1 || true; rm -rf "$tmp"' EXIT
openssl rand -hex 32 | tr -d '\n' > "$tmp/chave_unseal"
chmod 755 "$tmp"
chmod 644 "$tmp/chave_unseal"

# Volumes anônimos herdam da imagem o dono openbao; `docker rm -v` os apaga.
# Limites minúsculos para o vigia girar várias vezes durante o teste.
docker run -d --name "$nome" --network none -e AUDITORIA_MAXIMO=4000 -e AUDITORIA_GUARDAR=200 -e AUDITORIA_INTERVALO=1 \
  -v "$PWD/infra/openbao/girar.sh:/openbao/girar.sh:ro" --entrypoint /bin/sh --hostname openbao --user 100:1000 \
  --read-only --cap-drop ALL --tmpfs /tmp -e BAO_ADDR=http://127.0.0.1:8200 \
  -v /openbao/file -v /openbao/logs \
  -v "$tmp:/run/secrets:ro" \
  -v "$PWD/infra/openbao/config.hcl:/openbao/config/config.hcl:ro" \
  -v "$PWD/infra/openbao/politica-api.hcl:/openbao/politica-api.hcl:ro" \
  openbao/openbao:2.7.4 /openbao/girar.sh server > /dev/null

bao() { docker exec -e BAO_TOKEN "$nome" bao "$@"; }
ok() { echo "ok   $1"; }
morre() { echo "FALHOU: $1" >&2; exit 1; }
aberto() { for _ in $(seq 30); do bao status > /dev/null 2>&1 && return; sleep 1; done; morre "cofre não abriu"; }

for _ in $(seq 30); do
  estado=0; bao operator init -status > /dev/null 2>&1 || estado=$?
  [[ $estado != 1 ]] && break
  sleep 1
done
BAO_TOKEN=$(bao operator init -recovery-shares=1 -recovery-threshold=1 | awk -F': ' '/^Initial Root Token:/ {printf "%s", $2}')
export BAO_TOKEN
aberto
bao secrets enable -path=segredos -version=2 kv > /dev/null
bao auth enable approle > /dev/null
bao policy write lastro-api /openbao/politica-api.hcl > /dev/null
bao write auth/approle/role/lastro-api token_policies=lastro-api > /dev/null
role=$(bao read -field=role_id auth/approle/role/lastro-api/role-id)
secret=$(bao write -f -field=secret_id auth/approle/role/lastro-api/secret-id)
BAO_TOKEN=$(bao write -field=token auth/approle/login role_id="$role" secret_id="$secret")

valor=valor-marcador-$RANDOM$RANDOM
bao kv put segredos/teste v="$valor" > /dev/null
[[ $(bao kv get -field=v segredos/teste) == "$valor" ]] || morre "leitura do segredo"

# Com todos os arquivos: o vigia pode ter girado depois da leitura.
linhas=$(docker exec "$nome" sh -c 'cat /openbao/logs/auditoria.log*')
grep -q '"operation":"read".*"path":"segredos/data/teste"' <<< "$linhas" || morre "leitura sem linha na auditoria"
ok "ler um segredo gera linha na auditoria"
for v in "$valor" "$secret" "$BAO_TOKEN"; do
  if grep -qF -- "$v" <<< "$linhas"; then morre "valor em texto na auditoria"; fi
done
grep -q 'hmac-sha256:' <<< "$linhas" || morre "auditoria sem HMAC"
ok "auditoria sem valor, secret_id nem token em texto"

# O vigia gira sozinho. Cada leitura tem de estar em algum dos arquivos, e uma vez só.
eventos() { docker exec "$nome" sh -c 'cat /openbao/logs/auditoria.log*' | grep -c '"type":"response".*"path":"segredos/data/teste"'; }
arquivos() { docker exec "$nome" sh -c 'ls /openbao/logs/auditoria.log.* 2> /dev/null | wc -l'; }
antes=$(eventos)
for i in $(seq 60); do
  bao kv get segredos/teste > /dev/null || morre "o cofre parou de responder durante a rotação"
  ((i % 10)) || sleep 1.2
done
sleep 2
(($(arquivos) >= 3)) || morre "o vigia não girou: $(arquivos) arquivo(s)"
[[ $(eventos) == $((antes + 60)) ]] || morre "evento perdido na rotação: esperados $((antes + 60)), há $(eventos)"
ok "gira sozinho, sem parar o cofre e sem perder evento"
bao kv get segredos/teste > /dev/null
[[ $(eventos) == $((antes + 61)) ]] || morre "o cofre deixou de gravar depois de girar"

girar() { docker exec "$@" "$nome" /bin/sh /openbao/girar.sh uma-vez 2>&1; }
# Daqui em diante quem gira é o teste: o vigia parado não muda a contagem no meio. A trava
# garante que ele não é parado no meio de uma rotação.
docker exec "$nome" flock /openbao/logs/giro.trava pkill -STOP -f 'girar[.]sh server' || morre "sem vigia para parar"

# Duas rotações ao mesmo tempo, com o último `mv` de uma atrasado: nenhuma sobrescreve a outra.
bao kv get segredos/teste > /dev/null
antes=$(eventos)
docker exec -e AUDITORIA_MAXIMO=1 -e AUDITORIA_GUARDAR=200 "$nome" sh -c '
  mv() { [ "$1" != /openbao/logs/auditoria.log ] || sleep 4; command mv "$@"; }
  . /openbao/girar.sh' girar uma-vez > /dev/null 2>&1 &
lenta=$!
sleep 1
girar -e AUDITORIA_MAXIMO=1 -e AUDITORIA_GUARDAR=200 > /dev/null
bao kv get segredos/teste > /dev/null
wait "$lenta" || true
[[ $(eventos) == $((antes + 1)) ]] || morre "duas rotações juntas perderam evento: esperados $((antes + 1)), há $(eventos)"
ok "duas rotações ao mesmo tempo não perdem evento"

bao kv get segredos/teste > /dev/null
girar -e AUDITORIA_GUARDAR=2 -e AUDITORIA_MAXIMO=1 > /dev/null
[[ $(arquivos) == 2 ]] || morre "guardou $(arquivos) arquivos, o limite era 2"
ok "guarda só a quantidade pedida"
[[ $(girar -e DISCO_MINIMO_KB=999999999999) == *AVISO*disco* ]] || morre "sem aviso de disco"
[[ $(girar) != *AVISO* ]] || morre "aviso de disco sem motivo"
ok "avisa quando o disco está acabando"
if girar -e AUDITORIA_GUARDAR=0 > /dev/null; then morre "aceitou guardar zero arquivos"; fi

antes=$(eventos)
docker restart "$nome" > /dev/null
aberto
bao kv get segredos/teste > /dev/null
(($(eventos) > antes)) || morre "auditoria parou após reinício"
ok "reabre sozinho após reinício, com a auditoria ligada"
