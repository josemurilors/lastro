#!/usr/bin/env bash
# Gera os segredos locais em ./segredos sem sobrescrever os existentes.
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p segredos
chmod 700 segredos

gerar() { # nome bytes
  [[ -s segredos/$1 ]] || openssl rand -hex "$2" | tr -d '\n' > "segredos/$1"
}
for senha in senha_postgres senha_dono senha_app senha_copia senha_executor; do gerar "$senha" 24; done
gerar chave_hmac 32
# Hex e não binário: o OpenBao apara espaços do arquivo e corromperia uma chave crua.
gerar chave_unseal 32
# Preenchidos depois: role_id/secret_id por iniciar-cofre.sh, conta_local por conta-local.sh,
# senha_ldap e ldap_ca (PEM) à mão, só em instalação com AD. executor_*, só com o perfil `acessos`.
touch segredos/{role_id,secret_id,executor_role_id,executor_secret_id,conta_local,senha_ldap,ldap_ca}

# O Compose monta o arquivo com o dono do host e os contêineres usam outros UIDs.
# Quem protege no host é o diretório 0700.
chmod 644 segredos/{senha_*,chave_hmac,chave_unseal,role_id,secret_id,executor_role_id,executor_secret_id,conta_local,ldap_ca}
