#!/usr/bin/env bash
# Inicializa o OpenBao e grava as credenciais da API e da cópia. Pode rodar de novo: cria só o que
# falta, gerando um token root passageiro pela chave de recuperação quando precisa.
set -euo pipefail
cd "$(dirname "$0")/.."

bao() { docker compose exec -T -e BAO_TOKEN openbao bao "$@"; }
privado() { (umask 077; cat > "$1"); }
aberto() {
  for _ in $(seq 30); do
    bao status > /dev/null 2>&1 && return
    sleep 1
  done
  echo "o cofre não abriu" >&2
  return 1
}
campo() { sed -n "s/.*\"$1\": \"\([^\"]*\)\".*/\1/p"; }

# O 2.7 só gera root sem token se o listener for reaberto. Religa o cofre com essa opção, usa a
# chave de recuperação e religa normal. Segredos vão por stdin ou ficam em variáveis deste script.
religar_normal() {
  [[ -n ${aberta-} ]] || return 0
  rm -rf "$aberta"
  aberta=
  docker compose up -d --no-deps --force-recreate openbao > /dev/null 2>&1
}
gerar_root() {
  local arquivos=${COMPOSE_FILE-} inicio nonce otp codificado token="" n c i
  local -a bytes
  [[ -n $arquivos ]] || arquivos=$(sed -n 's/^COMPOSE_FILE=//p' .env 2> /dev/null || true)
  [[ -n $arquivos ]] || arquivos=docker-compose.yml$([[ -f docker-compose.override.yml ]] && echo :docker-compose.override.yml || true)
  aberta=$(mktemp -d)
  trap religar_normal EXIT
  sed 's/tls_disable = true/&\n  disable_unauthed_generate_root_endpoints = false/' infra/openbao/config.hcl > "$aberta/config.hcl"
  printf 'services:\n  openbao:\n    volumes:\n      - %s/config.hcl:/openbao/config/config.hcl:ro\n' "$aberta" > "$aberta/root.yml"
  chmod 755 "$aberta"
  chmod 644 "$aberta/config.hcl"
  COMPOSE_FILE=$arquivos:$aberta/root.yml docker compose up -d --no-deps --force-recreate openbao > /dev/null 2>&1
  aberto
  inicio=$(bao write -f -format=json sys/generate-root/attempt)
  nonce=$(campo nonce <<< "$inicio")
  otp=$(campo otp <<< "$inicio")
  codificado=$(printf '{"nonce":"%s","key":"%s"}' "$nonce" "$(< segredos/chave_recuperacao)" \
    | bao write -format=json sys/generate-root/update - | campo encoded_token)
  [[ -n $codificado ]] || { echo "a chave de recuperação não gerou o token root" >&2; return 1; }
  # token = base64(codificado) XOR otp, byte a byte.
  while ((${#codificado} % 4)); do codificado+="="; done
  mapfile -t bytes < <(base64 -d <<< "$codificado" | od -An -v -tu1 -w1)
  for i in "${!bytes[@]}"; do
    printf -v n '%d' "'${otp:i:1}"
    printf -v c '%02x' $((bytes[i] ^ n))
    printf -v c '%b' "\\x$c"
    token+=$c
  done
  religar_normal
  BAO_TOKEN=$token
}

# Acesso a servidores (perfil `acessos`): mount maquinas/ e credencial própria do executor.
servicos=$(docker compose config --services)
acessos=
if grep -qx executor <<< "$servicos"; then acessos=1; fi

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

if [[ -s segredos/token_root ]]; then
  BAO_TOKEN=$(< segredos/token_root)
elif [[ -s segredos/role_id && -s segredos/secret_id && -s segredos/copia_role_id && -s segredos/copia_secret_id ]] \
  && [[ -z $acessos || -s segredos/executor_role_id && -s segredos/executor_secret_id ]]; then
  echo "Cofre já inicializado; nada a fazer."
  exit 0
elif [[ -s segredos/chave_recuperacao ]]; then
  gerar_root
else
  echo "Cofre inicializado, mas sem token root nem chave de recuperação. Veja docs/seguranca.md." >&2
  exit 1
fi
export BAO_TOKEN
aberto

# Sem `| grep -q`: com pipefail, o grep que sai cedo derruba o comando da esquerda.
montados=$(bao secrets list)
metodos=$(bao auth list)
grep -q '^segredos/' <<< "$montados" || bao secrets enable -path=segredos -version=2 kv
grep -q '^approle/' <<< "$metodos" || bao auth enable approle

papel() { # nome arquivo_role arquivo_secret parâmetros...
  local nome=$1 role=$2 secret=$3
  shift 3
  bao write "auth/approle/role/$nome" token_policies="$nome" token_no_default_policy=true \
    secret_id_ttl=0 secret_id_num_uses=0 "$@"
  # `>` mantém o inode, então o arquivo já montado na API enxerga o conteúdo novo.
  if [[ ! -s $role || ! -s $secret ]]; then
    bao read -field=role_id "auth/approle/role/$nome/role-id" > "$role"
    bao write -f -field=secret_id "auth/approle/role/$nome/secret-id" > "$secret"
  fi
}
# Por stdin: o arquivo montado no contêiner pode ser o de antes da atualização.
bao policy write lastro-api - < infra/openbao/politica-api.hcl
papel lastro-api segredos/role_id segredos/secret_id token_ttl=1h token_max_ttl=4h
# A cópia só lê o snapshot: não lê, grava nem lista segredo. Por stdin, para não mexer no Compose.
printf 'path "sys/storage/raft/snapshot" {\n  capabilities = ["read"]\n}\n' | bao policy write lastro-copia -
(umask 077; touch segredos/copia_role_id segredos/copia_secret_id)
papel lastro-copia segredos/copia_role_id segredos/copia_secret_id token_ttl=10m token_max_ttl=10m

if [[ -n $acessos ]]; then
  grep -q '^maquinas/' <<< "$montados" || bao secrets enable -path=maquinas -version=2 kv
  bao policy write lastro-executor - < infra/openbao/politica-executor.hcl
  touch segredos/executor_role_id segredos/executor_secret_id
  papel lastro-executor segredos/executor_role_id segredos/executor_secret_id token_ttl=1h token_max_ttl=4h
  chmod 644 segredos/executor_role_id segredos/executor_secret_id
fi

bao token revoke -self
rm -f segredos/token_root
echo "Cofre pronto."
