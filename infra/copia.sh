#!/usr/bin/env bash
# Cópia de segurança cifrada com rclone. Contrato em docs/copia.md.
#   copia.sh preparar <remoto:pasta> | kit | agora | conferir <data> | agendar | desligar | estado
#   copia.sh restaurar <data|ultima>   (o kit vem pela entrada padrão)
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."
raiz=$PWD
tmp=$raiz/segredos/copia.tmp
unidades=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user

falhar() {
  echo "cópia: $*" >&2
  motivo=$*
  exit 1
}
ao_sair() {
  local codigo=$?
  [[ -z ${com_trava-} ]] || rm -rf "$tmp"
  [[ $codigo == 0 || ${comando-} != agora ]] || registrar copia.falhou > /dev/null 2>&1 || true
  if [[ $codigo != 0 && ${comando-} == agora && -n ${DISPLAY-}${WAYLAND_DISPLAY-} ]] && command -v notify-send > /dev/null; then
    notify-send -u critical "Lastro: a cópia falhou" "${motivo:-veja: journalctl --user -u lastro-copia}" || true
  fi
}
trap ao_sair EXIT

# Uma operação por vez. O temporário, que tem o banco em claro, fica sob segredos/ (0700); o que
# sobrou de um processo morto à força é apagado aqui.
travar() {
  [[ -d segredos ]] || falhar "rode infra/preparar.sh antes"
  exec 9> segredos/copia.lock
  flock -n 9 || falhar "outra operação de cópia em andamento"
  com_trava=1
  rm -rf "$tmp"
  mkdir -m 700 "$tmp"
}

config=segredos # de onde vêm destino e senhas; a restauração usa a pasta temporária até poder gravar
valor() { # arquivo de segredos/
  [[ -s segredos/$1 ]] || falhar "falta segredos/$1; rode: infra/copia.sh preparar <remoto:pasta>"
  printf '%s' "$(< "segredos/$1")"
}
# Remoto cifrado só em variáveis de ambiente: o rclone.conf da pessoa não muda e nada vai em argumento.
montar() {
  RCLONE_CONFIG_LASTRO_TYPE=crypt
  if [[ $config == segredos ]]; then
    valor copia_destino > /dev/null
    valor copia_cifra_senha > /dev/null
    valor copia_cifra_sal > /dev/null
  fi
  RCLONE_CONFIG_LASTRO_REMOTE=$(< "$config/copia_destino")
  RCLONE_CONFIG_LASTRO_PASSWORD=$(rclone obscure - < "$config/copia_cifra_senha")
  RCLONE_CONFIG_LASTRO_PASSWORD2=$(rclone obscure - < "$config/copia_cifra_sal")
  export RCLONE_CONFIG_LASTRO_TYPE RCLONE_CONFIG_LASTRO_REMOTE RCLONE_CONFIG_LASTRO_PASSWORD RCLONE_CONFIG_LASTRO_PASSWORD2
}
nuvem() { rclone --ask-password=false "$@"; }

# Só é cópia o que tem manifesto, que sobe por último. Mais nova primeiro.
listar() {
  local arquivos
  arquivos=$(nuvem lsf -R --files-only --max-depth 2 LASTRO:) || falhar "não consegui listar o destino"
  sed -nE 's|^lastro-([0-9]{8}T[0-9]{6}Z)/manifesto$|\1|p' <<< "$arquivos" | sort -r
}
resolver() { # data, prefixo de data ou "ultima"
  local todas achada prefixo=${1//[-:]/}
  [[ $1 != ultima ]] || prefixo=
  todas=$(listar)
  achada=$(grep -m1 "^$prefixo" <<< "$todas" || true)
  [[ -n $achada ]] || falhar "não há cópia completa de '$1'. Disponíveis: $(tr '\n' ' ' <<< "$todas")"
  echo "$achada"
}

# Sem `| grep -q`: com pipefail, o grep que sai cedo derruba o compose e o cofre "sumiria".
tem_cofre() {
  local servicos
  servicos=$(docker compose config --services) || falhar "o compose não leu a configuração"
  grep -qx openbao <<< "$servicos"
}
sql() { docker compose exec -T postgres psql -XAtq -v ON_ERROR_STOP=1 -U postgres -d "${2:-lastro}" -c "$1"; }
registrar() { sql "SELECT auditar(NULL, '$1', 'copia')"; }
# Uma linha: migração | contagens | último hash da auditoria.
consulta="SELECT concat_ws('|',
  (SELECT max(version) FROM _sqlx_migrations),
  format('documentos=%s revisoes=%s segredos=%s auditoria=%s usuarios=%s canais=%s',
    (SELECT count(*) FROM documentos), (SELECT count(*) FROM revisoes), (SELECT count(*) FROM segredos),
    (SELECT count(*) FROM auditoria), (SELECT count(*) FROM usuarios), (SELECT count(*) FROM canais)),
  (SELECT coalesce(encode(hash, 'hex'), '') FROM auditoria ORDER BY seq DESC LIMIT 1));"

# Dump e contagens do manifesto saem do mesmo retrato do banco, com o sistema de pé.
copiar_banco() {
  local retrato linha
  coproc SQL { docker compose exec -T postgres bash -c 'PGPASSWORD=$(< /run/secrets/senha_copia) exec psql -XAtq -v ON_ERROR_STOP=1 -h 127.0.0.1 -U lastro_copia -d lastro'; }
  local pid=$SQL_PID entrada=${SQL[1]} saida=${SQL[0]}
  printf 'BEGIN ISOLATION LEVEL REPEATABLE READ; SELECT pg_export_snapshot();\n' >&"$entrada"
  read -r -t 60 retrato <&"$saida" || falhar "o banco não respondeu"
  printf '%s\n' "${consulta//$'\n'/ }" >&"$entrada"
  read -r -t 60 linha <&"$saida" || falhar "o banco não respondeu"
  [[ $retrato =~ ^[0-9A-F-]+$ ]] || falhar "retrato do banco inválido"
  docker compose exec -T postgres bash -c 'PGPASSWORD=$(< /run/secrets/senha_copia) exec pg_dump -h 127.0.0.1 -U lastro_copia -Fc --snapshot="$1" lastro' \
    _ "$retrato" < /dev/null > "$tmp/banco.dump" || falhar "pg_dump falhou"
  printf 'COMMIT;\n\\q\n' >&"$entrada"
  wait "$pid" || falhar "a consulta do manifesto falhou"
  IFS='|' read -r migracao contagens hash <<< "$linha"
}

copiar_cofre() {
  [[ -s segredos/copia_role_id && -s segredos/copia_secret_id ]] \
    || falhar "o cofre não tem credencial de snapshot; rode infra/iniciar-cofre.sh"
  local token
  token=$(printf '{"role_id":"%s","secret_id":"%s"}' "$(< segredos/copia_role_id)" "$(< segredos/copia_secret_id)" \
    | docker compose exec -T openbao bao write -field=token auth/approle/login -) || falhar "o cofre recusou a credencial de snapshot"
  BAO_TOKEN=$token docker compose exec -T -e BAO_TOKEN openbao bao operator raft snapshot save /tmp/copia.snap > /dev/null \
    || falhar "o snapshot do cofre falhou"
  docker compose exec -T openbao sh -c 'cat /tmp/copia.snap && rm /tmp/copia.snap' < /dev/null > "$tmp/cofre.snap"
  [[ -s $tmp/cofre.snap ]] || falhar "snapshot do cofre vazio"
}

# Baixa uma cópia e confere cada arquivo com o manifesto.
baixar() { # data pasta
  local nome tamanho soma n=0
  nuvem copy "LASTRO:lastro-$1" "$2" || falhar "conferência falhou: não consegui baixar e decifrar a cópia $1"
  [[ -s $2/manifesto ]] || falhar "conferência falhou: cópia $1 sem manifesto"
  while read -r _ nome tamanho soma; do
    [[ -f $2/$nome && $(stat -c %s "$2/$nome") == "$tamanho" && $(sha256sum < "$2/$nome") == "$soma  -" ]] \
      || falhar "conferência falhou: $nome não confere com o manifesto"
    n=$((n + 1))
  done < <(grep '^arquivo: ' "$2/manifesto")
  ((n)) || falhar "conferência falhou: manifesto sem arquivos"
}

# Apaga só os nomes que a cópia cria, manifesto primeiro. Arquivo alheio segura a pasta.
apagar() {
  local f restam
  # Com o manifesto no lugar a cópia continua valendo: apagar o resto a deixaria oca.
  if ! nuvem deletefile "LASTRO:lastro-$1/manifesto" 2> /dev/null; then
    restam=$(nuvem lsf --files-only "LASTRO:lastro-$1" 2> /dev/null) || restam=manifesto
    if grep -qx manifesto <<< "$restam"; then
      echo "cópia: não consegui apagar a cópia $1; ficou inteira" >&2
      return 0
    fi
  fi
  for f in banco.dump cofre.snap; do
    nuvem deletefile "LASTRO:lastro-$1/$f" 2> /dev/null || true
  done
  nuvem rmdir "LASTRO:lastro-$1" 2> /dev/null || true
}
# 7 diárias, 4 semanais, 12 mensais: a mais nova de cada dia, semana ISO e mês que tem cópia.
reter() {
  local c d s m guardar boas pastas
  local -A dia=() semana=() mes=()
  boas=$(listar)
  for c in $boas; do
    d=${c:0:8} m=${c:0:6} guardar=
    s=$(date -u -d "$d" +%G%V)
    if [[ -z ${dia[$d]-} && ${#dia[@]} -lt 7 ]]; then dia[$d]=1 guardar=1; fi
    if [[ -z ${semana[$s]-} && ${#semana[@]} -lt 4 ]]; then semana[$s]=1 guardar=1; fi
    if [[ -z ${mes[$m]-} && ${#mes[@]} -lt 12 ]]; then mes[$m]=1 guardar=1; fi
    [[ -n $guardar ]] || apagar "$c"
  done
  # Sobras de envio interrompido: só depois de haver uma cópia nova conferida, que é agora.
  pastas=$(nuvem lsf --dirs-only LASTRO:)
  while read -r c; do
    [[ -z $c ]] || grep -qx "$c" <<< "$boas" || apagar "$c"
  done <<< "$(sed -nE 's|^lastro-([0-9]{8}T[0-9]{6}Z)/$|\1|p' <<< "$pastas")"
}

agora() {
  travar
  montar
  docker compose exec -T postgres true < /dev/null || falhar "o banco não está no ar"
  local nome arquivos=(banco.dump) f
  nome=$(date -u +%Y%m%dT%H%M%SZ)
  if tem_cofre; then
    arquivos+=(cofre.snap)
  elif [[ $(sql 'SELECT count(*) FROM segredos') != 0 ]]; then
    falhar "há senhas no banco, mas o perfil cofre não está ativo (COMPOSE_PROFILES=cofre no .env)"
  fi
  # Banco antes do cofre: a API grava no cofre antes do banco, então toda senha que o dump cita já
  # está no snapshot tirado depois. O contrário deixaria referência sem valor.
  copiar_banco
  [[ ! " ${arquivos[*]} " == *cofre.snap* ]] || copiar_cofre
  {
    echo "lastro-copia: 1"
    echo "data: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "versao: $(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
    echo "migracao: $migracao"
    for f in "${arquivos[@]}"; do
      echo "arquivo: $f $(stat -c %s "$tmp/$f") $(sha256sum < "$tmp/$f" | cut -d' ' -f1)"
    done
    echo "contagens: $contagens"
    echo "auditoria_hash: $hash"
    echo "falta_no_destino: chave_unseal chave_hmac chave_recuperacao (estão no kit); conta_local senha_ldap ldap_ca .env (recriar)"
  } > "$tmp/manifesto"
  for f in "${arquivos[@]}" manifesto; do
    nuvem copyto "$tmp/$f" "LASTRO:lastro-$nome/$f" || falhar "o envio de $f falhou"
  done
  baixar "$nome" "$tmp/volta"
  cmp -s "$tmp/manifesto" "$tmp/volta/manifesto" || falhar "conferência falhou: o manifesto voltou diferente"
  echo "$nome" > segredos/copia_ultima
  reter
  # A tela Registros lê daqui a última cópia boa.
  registrar copia.feita > /dev/null || echo "cópia: não consegui registrar a cópia na auditoria" >&2
  echo "Cópia $nome enviada e conferida."
  # Disco cheio para o cofre: quem roda a cópia precisa saber.
  ! tem_cofre || docker compose exec -T openbao /bin/sh /openbao/girar.sh disco < /dev/null || true
}

preparar() {
  local destino=${1-}
  [[ -n $destino ]] || falhar "uso: infra/copia.sh preparar <remoto:pasta>"
  travar
  # Caminho local vira absoluto: o timer não roda na pasta de quem preparou.
  [[ $destino == *:* ]] || destino=$(realpath -m "$destino")
  (
    umask 077
    printf '%s' "$destino" > segredos/copia_destino
    # Nunca troca senha existente: as cópias já feitas ficariam ilegíveis.
    for f in copia_cifra_senha copia_cifra_sal; do
      [[ -s segredos/$f ]] || openssl rand -hex 32 | tr -d '\n' > "segredos/$f"
    done
  )
  montar
  local prova=teste-$$-$RANDOM
  printf '%s' "$prova" | nuvem rcat "LASTRO:$prova/prova" || falhar "não consegui escrever no destino"
  [[ $(nuvem cat "LASTRO:$prova/prova") == "$prova" ]] || falhar "não consegui ler do destino"
  nuvem deletefile "LASTRO:$prova/prova" || falhar "não consegui apagar no destino"
  nuvem rmdir "LASTRO:$prova" 2> /dev/null || true
  echo "Destino pronto. Agora rode 'infra/copia.sh kit' e guarde o kit fora desta máquina."
}

texto_do_kit() {
  printf 'destino: %s\n' "$(valor copia_destino)"
  printf 'copia_senha: %s\n' "$(valor copia_cifra_senha)"
  printf 'copia_sal: %s\n' "$(valor copia_cifra_sal)"
  printf 'chave_unseal: %s\n' "$(valor chave_unseal)"
  printf 'chave_hmac: %s\n' "$(valor chave_hmac)"
  [[ ! -s segredos/chave_recuperacao ]] || printf 'chave_recuperacao: %s\n' "$(< segredos/chave_recuperacao)"
}
marca_do_kit() { texto_do_kit | sha256sum | cut -d' ' -f1; }
kit_confirmado() {
  local marca
  [[ -s segredos/copia_kit ]] || return 1
  marca=$(marca_do_kit)
  [[ $(cut -d' ' -f2 segredos/copia_kit) == "$marca" ]]
}
kit() {
  [[ -t 0 && -t 1 ]] || falhar "o kit só é mostrado num terminal interativo"
  local texto senha digitado
  senha=$(valor copia_cifra_senha)
  texto=$(texto_do_kit)
  echo "Guarde FORA desta máquina (gerenciador de senhas ou papel). Sem isto não há restauração."
  echo
  printf '%s\n\n' "$texto"
  read -rsp "Digite os 6 últimos caracteres de copia_senha: " digitado
  echo
  [[ $digitado == "${senha: -6}" ]] || falhar "não confere; o kit não foi confirmado"
  (umask 077; echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) $(marca_do_kit)" > segredos/copia_kit)
  echo "Kit confirmado. Limpe a tela (clear) e a rolagem do terminal."
}

agendar() {
  kit_confirmado || falhar "confirme o kit antes: infra/copia.sh kit"
  [[ $raiz != *[\"%\\]* ]] || falhar "o caminho do projeto tem caractere que o systemd não aceita"
  local rclone_em
  rclone_em=$(dirname "$(command -v rclone)")
  mkdir -p "$unidades"
  cat > "$unidades/lastro-copia.service" << FIM
[Unit]
Description=Lastro: cópia de segurança cifrada

[Service]
Type=oneshot
Environment="PATH=$rclone_em:/usr/local/bin:/usr/bin:/bin"
ExecStart="$raiz/infra/copia.sh" agora
FIM
  cat > "$unidades/lastro-copia.timer" << FIM
[Unit]
Description=Lastro: cópia diária

[Timer]
OnCalendar=daily
Persistent=true
RandomizedDelaySec=15min

[Install]
WantedBy=timers.target
FIM
  systemctl --user daemon-reload
  systemctl --user enable --now lastro-copia.timer
  echo "Cópia diária ligada. Sem sessão aberta, só roda com: loginctl enable-linger"
}
desligar() {
  systemctl --user disable --now lastro-copia.timer 2> /dev/null || true
  rm -f "$unidades/lastro-copia.service" "$unidades/lastro-copia.timer"
  systemctl --user daemon-reload
  echo "Cópia diária desligada."
}

estado() {
  montar
  local todas ultima limite
  todas=$(listar)
  echo "Cópias completas no destino:"
  if [[ -n $todas ]]; then
    printf '%s\n' "$todas"
    nuvem size LASTRO:
  fi
  [[ ! -e $unidades/lastro-copia.timer ]] || systemctl --user list-timers --no-pager lastro-copia.timer || true
  kit_confirmado || echo "Aviso: o kit não está confirmado (ou mudou). Rode infra/copia.sh kit."
  [[ -s segredos/copia_ultima ]] || falhar "nenhuma cópia boa registrada"
  ultima=$(< segredos/copia_ultima)
  echo "Última cópia boa: $ultima"
  limite=$(date -u -d '48 hours ago' +%Y%m%dT%H%M%SZ)
  [[ $ultima > $limite ]] || falhar "a última cópia boa tem mais de 48 h"
}

restaurar() {
  [[ -n ${1-} ]] || falhar "uso: infra/copia.sh restaurar <data|ultima>"
  [[ -s segredos/senha_postgres ]] || falhar "rode infra/preparar.sh antes"
  travar
  local linha
  local -A kit=()
  [[ ! -t 0 ]] || echo "Cole o kit e termine com uma linha vazia (nada aparece na tela)." >&2
  while IFS= read -rs linha || [[ -n $linha ]]; do
    linha=${linha%$'\r'}
    if [[ $linha =~ ^(destino|copia_senha|copia_sal|chave_unseal|chave_hmac|chave_recuperacao):\ (.+)$ ]]; then
      kit[${BASH_REMATCH[1]}]=${BASH_REMATCH[2]}
    elif [[ -z $linha && -n ${kit[chave_hmac]-} ]]; then
      break
    fi
  done
  local campo
  for campo in destino copia_senha copia_sal chave_unseal chave_hmac; do
    [[ -n ${kit[$campo]-} ]] || falhar "o kit está sem '$campo'"
  done
  # Fica no temporário até a instalação ser aceita: recusar não pode trocar a configuração dela.
  config=$tmp
  (
    umask 077
    printf '%s' "${kit[destino]}" > "$tmp/copia_destino"
    printf '%s' "${kit[copia_senha]}" > "$tmp/copia_cifra_senha"
    printf '%s' "${kit[copia_sal]}" > "$tmp/copia_cifra_sal"
  )
  montar

  local data volta=$tmp/volta com_cofre=
  data=$(resolver "$1")
  # Tudo é baixado e conferido antes de tocar na instalação.
  baixar "$data" "$volta"
  if grep -q '^arquivo: cofre.snap ' "$volta/manifesto"; then
    com_cofre=1
    tem_cofre || falhar "a cópia tem cofre: ponha COMPOSE_PROFILES=cofre no .env"
    [[ -n ${kit[chave_recuperacao]-} ]] || falhar "o kit está sem 'chave_recuperacao'"
  fi

  docker compose up -d --wait postgres > /dev/null 2>&1 || falhar "o banco não subiu"
  if [[ $(sql "SELECT to_regclass('documentos') IS NOT NULL") == t ]]; then
    [[ $(sql 'SELECT (SELECT count(*) FROM documentos) + (SELECT count(*) FROM segredos) + (SELECT count(*) FROM auditoria)
      + (SELECT count(*) FROM usuarios) + (SELECT count(*) - 1 FROM canais) + (SELECT count(*) - 1 FROM categorias)') == 0 ]] \
      || falhar "o banco já tem dados; a restauração é só para instalação vazia"
  fi
  if [[ -n $com_cofre ]]; then
    local estado=0
    docker compose up -d --no-deps openbao > /dev/null 2>&1 || falhar "o cofre não subiu"
    for _ in $(seq 30); do
      estado=0
      docker compose exec -T openbao bao operator init -status > /dev/null 2>&1 < /dev/null || estado=$?
      [[ $estado != 1 ]] && break
      sleep 1
    done
    [[ $estado == 2 ]] || falhar "o cofre já tem dados (ou não respondeu); a restauração é só para instalação vazia"
  fi

  docker compose stop caddy api > /dev/null 2>&1 || true
  # À parte: sem o perfil `acessos` o serviço não existe. Nada pode executar durante o restore.
  docker compose stop executor > /dev/null 2>&1 || true
  (umask 077; cp "$tmp"/copia_{destino,cifra_senha,cifra_sal} segredos/)
  # `>` mantém o inode e a permissão dos arquivos que o Compose já monta.
  printf '%s' "${kit[chave_hmac]}" > segredos/chave_hmac
  printf '%s' "${kit[chave_unseal]}" > segredos/chave_unseal

  # Se falhar daqui em diante, a instalação fica pela metade: apague os volumes e repita.
  sql 'DROP DATABASE lastro WITH (FORCE)' postgres
  sql 'CREATE DATABASE lastro OWNER lastro_dono' postgres
  # A cópia pode conceder ao executor; um volume antigo não tem o papel.
  [[ $(sql "SELECT count(*) FROM pg_roles WHERE rolname = 'lastro_executor'" postgres) == 1 ]] \
    || sql 'CREATE ROLE lastro_executor LOGIN' postgres
  docker compose exec -T postgres pg_restore -U postgres -d lastro --exit-on-error --single-transaction \
    < "$volta/banco.dump" || falhar "pg_restore falhou"

  if [[ -n $com_cofre ]]; then
    local token
    docker compose up -d --no-deps --force-recreate openbao > /dev/null 2>&1 || falhar "o cofre não subiu"
    for _ in $(seq 30); do
      estado=0
      docker compose exec -T openbao bao operator init -status > /dev/null 2>&1 < /dev/null || estado=$?
      [[ $estado != 1 ]] && break
      sleep 1
    done
    # Um cofre novo, com root passageiro, recebe o snapshot; depois valem as chaves antigas.
    token=$(docker compose exec -T openbao bao operator init -recovery-shares=1 -recovery-threshold=1 < /dev/null \
      | awk -F': ' '/^Initial Root Token:/ {printf "%s", $2}')
    [[ -n $token ]] || falhar "não consegui iniciar o cofre"
    for _ in $(seq 30); do
      docker compose exec -T openbao bao status > /dev/null 2>&1 < /dev/null && break
      sleep 1
    done
    docker compose exec -T openbao sh -c 'cat > /tmp/copia.snap' < "$volta/cofre.snap"
    BAO_TOKEN=$token docker compose exec -T -e BAO_TOKEN openbao bao operator raft snapshot restore -force /tmp/copia.snap < /dev/null \
      || falhar "o cofre recusou o snapshot"
    (umask 077; printf '%s' "${kit[chave_recuperacao]}" > segredos/chave_recuperacao)
    : > segredos/role_id
    : > segredos/secret_id
    : > segredos/executor_role_id
    : > segredos/executor_secret_id
    rm -f segredos/token_root segredos/copia_role_id segredos/copia_secret_id
    docker compose up -d --no-deps --force-recreate openbao > /dev/null 2>&1
    infra/iniciar-cofre.sh > /dev/null || falhar "não consegui recriar as credenciais do cofre"
  fi

  local quebra revisoes migracao contagens hash
  quebra=$(sql 'SELECT verificar_auditoria()')
  [[ -z $quebra ]] || falhar "a auditoria restaurada não confere a partir do evento $quebra"
  revisoes=$(sql 'SELECT count(*) FROM verificar_revisoes()')
  [[ $revisoes == 0 ]] || falhar "$revisoes revisões restauradas não conferem com a auditoria"
  IFS='|' read -r migracao contagens hash <<< "$(sql "$consulta")"
  [[ "contagens: $contagens" == "$(grep '^contagens: ' "$volta/manifesto")" ]] || falhar "as contagens diferem do manifesto"
  [[ "auditoria_hash: $hash" == "$(grep '^auditoria_hash: ' "$volta/manifesto")" ]] || falhar "o último hash da auditoria difere do manifesto"
  echo "$data" > segredos/copia_ultima

  # Aprovação de antes da cópia não volta a valer. Só depois de conferir o hash da auditoria, que
  # isto faz andar. Cópia anterior à 0017 não tem a tabela.
  if [[ $(sql "SELECT to_regclass('pedidos_de_acesso') IS NOT NULL") == t ]]; then
    sql "UPDATE pedidos_de_acesso SET estado = CASE estado WHEN 'executando' THEN 'desconhecido' ELSE 'cancelado' END,
      falha = 'restaurado de uma cópia' WHERE estado IN ('pendente', 'aprovado', 'executando')" > /dev/null \
      || falhar "não consegui encerrar os pedidos de acesso restaurados"
  fi

  local servicos
  servicos=$(docker compose config --services)
  if grep -qx executor <<< "$servicos"; then infra/acessos.sh || falhar "não consegui preparar o executor"; fi

  docker compose up -d > /dev/null 2>&1 || falhar "a restauração terminou, mas 'docker compose up -d' falhou"
  echo "Restaurada a cópia $data (migração $migracao; $contagens)."
  echo "Falta recriar o que não vai na cópia: infra/conta-local.sh <login>, .env e, com AD, segredos/senha_ldap e ldap_ca."
}

comando=${1-}
case $comando in
  preparar) preparar "${2-}" ;;
  kit) kit ;;
  agora) agora ;;
  conferir)
    travar
    montar
    data=$(resolver "${2:-ultima}")
    baixar "$data" "$tmp/volta"
    echo "Cópia $data confere."
    ;;
  agendar) agendar ;;
  desligar) desligar ;;
  estado) estado ;;
  restaurar) restaurar "${2-}" ;;
  *) falhar "comandos: preparar, kit, agora, conferir, agendar, desligar, estado, restaurar" ;;
esac
