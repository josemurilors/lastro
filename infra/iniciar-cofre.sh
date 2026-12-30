#!/usr/bin/env bash
# Inicializa o OpenBao e grava role_id/secret_id. Pode rodar de novo: retoma ou não faz nada.
set -euo pipefail
cd "$(dirname "$0")/.."

bao() { docker compose exec -T -e BAO_TOKEN openbao bao "$@"; }
privado() { (umask 077; cat > "$1"); }

estado=0
for _ in $(seq 30); do
  estado=0
  bao operator init -status > /dev/null 2>&1 || estado=$?
  [[ $estado != 1 ]] && break
  sleep 1
done

if [[ $estado == 2 ]]; then
  saida=$(bao operator init -recovery-shares=1 -recovery-threshold=1)
  awk -F': ' '/^Recovery Key 1:/ {printf "%s", $2}' <<< "$saida" | privado segredos/chave_recuperacao
  # Fica em disco só até a revogação, para uma falha no meio poder ser retomada.
  awk -F': ' '/^Initial Root Token:/ {printf "%s", $2}' <<< "$saida" | privado segredos/token_root
  unset saida
elif [[ $estado != 0 ]]; then
  echo "OpenBao não respondeu. O contêiner está de pé?" >&2
  exit 1
fi

if [[ ! -s segredos/token_root ]]; then
  if [[ -s segredos/role_id && -s segredos/secret_id ]]; then
    echo "Cofre já inicializado; nada a fazer."
    exit 0
  fi
  echo "Cofre inicializado, mas sem token root nem credenciais. Veja 'Cofre' no README." >&2
  exit 1
fi

BAO_TOKEN=$(< segredos/token_root)
export BAO_TOKEN
for _ in $(seq 30); do bao status > /dev/null 2>&1 && break; sleep 1; done

bao secrets list | grep -q '^segredos/' || bao secrets enable -path=segredos -version=2 kv
bao auth list | grep -q '^approle/' || bao auth enable approle
bao policy write lastro-api /openbao/politica-api.hcl
bao write auth/approle/role/lastro-api token_policies=lastro-api token_no_default_policy=true \
  token_ttl=1h token_max_ttl=4h secret_id_ttl=0 secret_id_num_uses=0
# `>` mantém o inode, então o arquivo já montado na API enxerga o conteúdo novo.
bao read -field=role_id auth/approle/role/lastro-api/role-id > segredos/role_id
bao write -f -field=secret_id auth/approle/role/lastro-api/secret-id > segredos/secret_id

bao token revoke -self
rm segredos/token_root
echo "Cofre pronto."
