#!/usr/bin/env bash
# Aceite de docs/copia.md: cópia, desastre e restauração numa instalação descartável, com destino
# local, rclone.conf próprio e systemctl falso. Requisitos: imagem construída, rclone, shellcheck opcional.
set -euo pipefail
cd "$(dirname "$0")/.."
raiz=$PWD
tmp=$(mktemp -d)
inst=$tmp/inst
destino=$tmp/destino
projeto=lastro-teste-copia
export COMPOSE_PROJECT_NAME=$projeto COMPOSE_FILE=docker-compose.yml:portas.yml
unset COMPOSE_PROFILES
export RCLONE_CONFIG=$tmp/rclone.conf XDG_CONFIG_HOME=$tmp/config
URL=https://lastro.localhost:18444
TITULO=Titulo-Marcador-$RANDOM$RANDOM
TEXTO=texto-marcador-$RANDOM$RANDOM
VALOR=Cofre-Marcador-$RANDOM$RANDOM-x9
SENHA=$(openssl rand -hex 16)
export VALOR SENHA TITULO TEXTO

limpar() {
  touch "$tmp/parar"
  if [[ -f $inst/docker-compose.yml ]]; then
    (cd "$inst" && COMPOSE_PROFILES=cofre,acessos docker compose down -v --remove-orphans > /dev/null 2>&1) || true
  fi
  rm -rf "$tmp"
}
trap limpar EXIT

ok() { echo "ok   $1"; }
morre() {
  echo "FALHOU: $1" >&2
  tail -20 "$tmp/saidas.log" >&2 2> /dev/null || true
  exit 1
}

mkdir -p "$inst" "$destino" "$tmp/bin" "$tmp/config"
: > "$tmp/saidas.log"
: > "$tmp/segredos.txt"
printf '%s\n%s\n' "$VALOR" "$SENHA" >> "$tmp/segredos.txt"

# systemctl falso: nenhum timer é ligado de verdade. rclone com um corte no meio do envio.
printf '#!/bin/sh\necho "$*" >> "%s/systemctl.log"\n' "$tmp" > "$tmp/bin/systemctl"
cat > "$tmp/bin/rclone" << EOF
#!/usr/bin/env bash
if [[ -e $tmp/cortar && \$* == *copyto*cofre.snap* ]]; then kill -9 \$PPID; exit 1; fi
if [[ -e $tmp/presa && \$* == *deletefile*lastro-\$(cat $tmp/presa)/manifesto* ]]; then exit 1; fi
exec $(command -v rclone) "\$@"
EOF
chmod +x "$tmp/bin/"*
export PATH=$tmp/bin:$PATH

cp -r docker-compose.yml Caddyfile Cargo.toml infra "$inst/"
sed -i "s/^name: lastro\$/name: $projeto/" "$inst/docker-compose.yml"
printf 'services:\n  caddy:\n    ports: !override ["127.0.0.1:18081:80", "127.0.0.1:18444:443"]\n' > "$inst/portas.yml"
cd "$inst"
[[ $(docker compose config | grep -m1 '^name:') == "name: $projeto" ]] || morre "o projeto de teste não está isolado"

# Amostra os argumentos de todo processo (inclusive os dos contêineres) durante o roteiro inteiro.
(while [[ -d $tmp && ! -e $tmp/parar ]]; do ps -ewwo args=; sleep 0.05; done | awk '!visto[$0]++ { print; fflush() }' > "$tmp/ps.log") 2> /dev/null &
bash -c 'sleep 1; true' MARCADOR-DA-AMOSTRA

guardar_segredos() {
  local f
  for f in segredos/{copia_cifra_senha,copia_cifra_sal,chave_unseal,chave_hmac,chave_recuperacao,secret_id,executor_secret_id,copia_secret_id,senha_postgres,senha_dono,senha_app,senha_copia,senha_executor}; do
    if [[ -s $f ]]; then
      cat "$f" >> "$tmp/segredos.txt"
      echo >> "$tmp/segredos.txt"
    fi
  done
}
registrar() { "$@" >> "$tmp/saidas.log" 2>&1; }
exigir() { registrar "$@" || morre "$* falhou"; }
recusa() { # trecho-da-mensagem comando...
  local trecho=$1 saida
  shift
  if saida=$("$@" 2>&1); then morre "$* deveria falhar"; fi
  printf '%s\n' "$saida" >> "$tmp/saidas.log"
  [[ $saida == *"$trecho"* ]] || morre "$*: falhou sem dizer '$trecho': $saida"
}

subir() {
  exigir docker compose up -d --no-build
  for _ in $(seq 60); do
    curl -ksf "$URL/healthz" > /dev/null && return
    sleep 1
  done
  morre "a instalação não respondeu"
}
conta() { printf '%s\n%s\n' "$SENHA" "$SENHA" | infra/conta-local.sh plantao >> "$tmp/saidas.log" 2>&1 || morre "conta local"; }
instalar() { # com-cofre?
  exigir infra/preparar.sh
  if [[ $1 == cofre ]]; then echo COMPOSE_PROFILES=cofre > .env; else rm -f .env; fi
}
apagar_tudo() {
  guardar_segredos
  exigir env COMPOSE_PROFILES=cofre,acessos docker compose down -v --remove-orphans
  rm -rf segredos .env
}

# API: corpo por stdin, para senha nenhuma virar argumento. Deixa a resposta em $corpo.
csrf=
pedir() { # esperado método rota [python que imprime o corpo]
  local saida status dados=
  [[ -z ${4-} ]] || dados=$(python3 -c "import json,os;e=os.environ;print(json.dumps($4))")
  saida=$(printf '%s' "$dados" | curl -ksS -b "$tmp/jar" -c "$tmp/jar" -X "$2" ${csrf:+-H "x-csrf: $csrf"} \
    ${dados:+-H 'content-type: application/json' --data-binary @-} -w '\n%{http_code}' "$URL/api$3")
  status=${saida##*$'\n'}
  corpo=${saida%$'\n'*}
  [[ $status == "$1" ]] || morre "$2 $3 esperava $1, veio $status: $corpo"
}
json() { python3 -c "import json,sys;v=json.load(sys.stdin);print($1)" <<< "$corpo"; }
entrar() {
  rm -f "$tmp/jar"
  csrf=
  pedir 200 POST /sessao/local '{"login":"plantao","senha":e["SENHA"]}'
  csrf=$(json 'v["csrf"]')
}
revelar() {
  pedir 204 POST /sessao/confirmar '{"senha":e["SENHA"]}'
  pedir 200 POST "/segredos/$1/revelar"
  json 'v["valor"]'
}
ultima_copia() { infra/copia.sh estado 2> /dev/null | grep -oE '[0-9]{8}T[0-9]{6}Z' | sort | tail -1; }
nomes_no_destino() { (
  RCLONE_CONFIG_T_TYPE=crypt RCLONE_CONFIG_T_REMOTE=$destino
  RCLONE_CONFIG_T_PASSWORD=$(rclone obscure - < "$tmp/cifra_senha")
  RCLONE_CONFIG_T_PASSWORD2=$(rclone obscure - < "$tmp/cifra_sal")
  export RCLONE_CONFIG_T_TYPE RCLONE_CONFIG_T_REMOTE RCLONE_CONFIG_T_PASSWORD RCLONE_CONFIG_T_PASSWORD2
  rclone "$@"
); }

# --- preparação, kit e agendamento ---------------------------------------------------------------
instalar cofre
conta
subir
exigir infra/iniciar-cofre.sh
entrar
pedir 201 POST /documentos '{"tipo":"registro","canal_id":1,"titulo":e["TITULO"],"conteudo":e["TEXTO"]+"\nSenha do rack: ||"+e["VALOR"]+"||","grupo_segredo":"ti"}'
doc=$(json 'v["id"]')
segredo=$(json 'v["segredos"][0]["id"]')
pedir 201 POST "/documentos/$doc/revisoes" '{"base_numero":1,"titulo":e["TITULO"],"conteudo":e["TEXTO"]+" editado\nSenha do rack: {{secret:'"$segredo"'}}"}'
pedir 200 GET "/documentos/$doc"
conteudo=$(json 'v["conteudo"]')
[[ $(revelar "$segredo") == "$VALOR" ]] || morre "senha revelada antes da cópia"

exigir infra/copia.sh preparar "$destino"
cp segredos/copia_cifra_senha "$tmp/cifra_senha"
cp segredos/copia_cifra_sal "$tmp/cifra_sal"
[[ $(stat -c %a segredos/copia_cifra_senha) == 600 ]] || morre "senha da cópia sem 0600"
exigir infra/copia.sh preparar "$destino"
cmp -s "$tmp/cifra_senha" segredos/copia_cifra_senha || morre "preparar de novo trocou a senha"
[[ -z $(find "$destino" -type f) ]] || morre "o teste de escrita deixou arquivo no destino"

recusa "kit" infra/copia.sh agendar
recusa "terminal" infra/copia.sh kit < /dev/null
kit() { { sleep 3; tail -c 6 segredos/copia_cifra_senha; printf '\n'; sleep 2; } | script -qec "infra/copia.sh kit" /dev/null | tr -d '\r'; }
kit > "$tmp/kit_tela" || morre "kit não confirmou"
grep -E '^(destino|copia_senha|copia_sal|chave_unseal|chave_hmac|chave_recuperacao): ' "$tmp/kit_tela" > "$tmp/kit"
[[ $(wc -l < "$tmp/kit") == 6 ]] || morre "kit incompleto: $(cut -d: -f1 "$tmp/kit" | tr '\n' ' ')"
exigir infra/copia.sh agendar
unidades=$XDG_CONFIG_HOME/systemd/user
exigir systemd-analyze --user verify "$unidades/lastro-copia.service" "$unidades/lastro-copia.timer"
grep -q '^Persistent=true' "$unidades/lastro-copia.timer" || morre "timer sem Persistent"
grep -q 'enable --now lastro-copia.timer' "$tmp/systemctl.log" || morre "agendar não ligaria o timer"
cp segredos/chave_hmac "$tmp/hmac"
printf 'outra' > segredos/chave_hmac
recusa "kit" infra/copia.sh agendar
cat "$tmp/hmac" > segredos/chave_hmac
cat "$unidades"/lastro-copia.* > "$tmp/unidades.log"
exigir infra/copia.sh desligar
[[ ! -e $unidades/lastro-copia.timer ]] || morre "desligar deixou a unidade"
ok "preparar, kit confirmado em terminal, unidades verificadas e agendamento preso ao kit"

# --- cópia ----------------------------------------------------------------------------------------
recusa "nenhuma cópia" infra/copia.sh estado
exigir infra/copia.sh agora
exigir infra/copia.sh estado
primeira=$(ultima_copia)
[[ -n $primeira ]] || morre "estado não lista a cópia"
evento=$(docker compose exec -T postgres psql -XAtq -U postgres -d lastro -c 'SELECT acao FROM auditoria ORDER BY seq DESC LIMIT 1' < /dev/null)
[[ $evento == copia.feita ]] || morre "a cópia não entrou na auditoria: $evento"
exigir infra/copia.sh conferir "$primeira"
cp segredos/copia_ultima "$tmp/ultima"
date -u -d '49 hours ago' +%Y%m%dT%H%M%SZ > segredos/copia_ultima
recusa "48 h" infra/copia.sh estado
cp "$tmp/ultima" segredos/copia_ultima
[[ ! -e segredos/copia.tmp ]] || morre "sobrou temporário em claro"
ok "cópia feita e conferida; estado acusa atraso de mais de 48 h"

# --- 2: nada legível no destino -------------------------------------------------------------------
rclone_claro=$tmp/claro
nomes_no_destino copy "T:lastro-$primeira" "$rclone_claro"
docker compose exec -T postgres pg_restore -f - < "$rclone_claro/banco.dump" > "$tmp/claro.sql"
printf '%s\n' "$VALOR" > "$rclone_claro/controle"
procurar() { grep -rlaF -e "$1" "$2" > /dev/null; }
for termo in "$TITULO" "$TEXTO" "$VALOR"; do
  procurar "$termo" "$rclone_claro" || procurar "$termo" "$tmp/claro.sql" || morre "controle positivo: a busca não acha '$termo'"
  if procurar "$termo" "$destino"; then morre "texto em claro no destino"; fi
done
for nome in banco.dump cofre.snap manifesto lastro-; do
  grep -q -- "$nome" <<< "$(nomes_no_destino lsf -R T:)" || morre "controle positivo: $nome não está na cópia"
  if [[ -n $(find "$destino" -name "*$nome*") ]]; then morre "nome em claro no destino: $nome"; fi
  if procurar "$nome" "$destino"; then morre "nome em claro dentro de arquivo: $nome"; fi
done
ok "2: nenhum texto, título, senha ou nome de arquivo legível no destino"

# --- 4: queda no meio do envio ---------------------------------------------------------------------
sleep 1
touch "$tmp/cortar"
if registrar infra/copia.sh agora; then morre "o corte não derrubou a cópia"; fi
rm "$tmp/cortar"
parcial=$(nomes_no_destino lsf --dirs-only T: | grep -oE '[0-9]{8}T[0-9]{6}Z' | sort | tail -1)
[[ $parcial != "$primeira" ]] || morre "o corte não deixou cópia parcial"
[[ $(ultima_copia) == "$primeira" ]] || morre "cópia parcial listada como boa"
exigir infra/copia.sh conferir "$primeira"
ok "4: a cópia parcial não é listada e a anterior continua"

# Cofre desligado com senhas no banco: melhor falhar do que copiar pela metade.
recusa "cofre" env COMPOSE_PROFILES= infra/copia.sh agora
evento=$(docker compose exec -T postgres psql -XAtq -U postgres -d lastro -c 'SELECT acao FROM auditoria ORDER BY seq DESC LIMIT 1' < /dev/null)
[[ $evento == copia.falhou ]] || morre "a falha da cópia não entrou na auditoria: $evento"

# Instalação que já tinha o cofre antes da cópia: iniciar-cofre.sh cria a credencial que falta.
rm segredos/copia_role_id segredos/copia_secret_id
recusa "iniciar-cofre" infra/copia.sh agora
exigir infra/iniciar-cofre.sh
[[ -s segredos/copia_secret_id && ! -e segredos/token_root ]] || morre "credencial de snapshot"
config_do_cofre=$(docker compose exec -T openbao cat /openbao/config/config.hcl)
if [[ $config_do_cofre == *disable_unauthed* ]]; then
  morre "o cofre ficou com a geração de root aberta"
fi
sleep 1
exigir infra/copia.sh agora
boa=$(ultima_copia)
ok "instalação existente ganha a credencial de snapshot pela chave de recuperação"

# --- 1, 3 e 4: desastre e restauração ---------------------------------------------------------------
apagar_tudo
instalar cofre
estragar() { # posição-a-partir-do-fim arquivos... (todos com mais de 2 KiB, para não pegar só o manifesto)
  local f de_tras=$1
  while IFS= read -r f; do
    printf '\xff\xff' | dd of="$f" bs=1 seek=$(($(stat -c %s "$f") - de_tras)) conv=notrunc status=none
  done < <(find "$destino" -type f -size "+$2")
}
cp -r "$destino" "$tmp/destino.bom"
estragar 1500 2k
recusa "conferência" infra/copia.sh restaurar "$boa" < "$tmp/kit"
rm -rf "$destino" && cp -r "$tmp/destino.bom" "$destino"
recusa "não há cópia completa" infra/copia.sh restaurar "$parcial" < "$tmp/kit"
ok "3: byte trocado no destino faz a restauração falhar, sem tocar na instalação"

exigir infra/copia.sh restaurar "$boa" < "$tmp/kit"
conta
subir
entrar
pedir 200 GET "/documentos/$doc"
[[ $(json 'v["conteudo"]') == "$conteudo" && $(json 'v["numero"]') == 2 ]] || morre "conteúdo restaurado difere"
[[ $(revelar "$segredo") == "$VALOR" ]] || morre "a senha restaurada não é a mesma"
pedir 201 POST /segredos '{"rotulo":"depois","tipo":"senha","grupo_leitura":"ti","valor":"Gravado-Depois-77"}'
ok "1: apagado tudo, restaurado com o kit, e a senha é revelada igual"

# Recusar não pode mexer na instalação: outro destino continua configurado.
printf 'destino-desta-instalacao' > segredos/copia_destino
recusa "já tem dados" infra/copia.sh restaurar "$boa" < "$tmp/kit"
[[ $(< segredos/copia_destino) == destino-desta-instalacao ]] || morre "restaurar recusado trocou a configuração da cópia"
printf '%s' "$destino" > segredos/copia_destino
pedir 200 GET "/documentos/$doc"
ok "6: restaurar sobre dados existentes é recusado"

exigir infra/copia.sh conferir "$boa"
cp -r "$destino" "$tmp/destino.bom2"
estragar 3 0
recusa "conferência" infra/copia.sh conferir "$boa"
rm -rf "$destino" && cp -r "$tmp/destino.bom2" "$destino"
ok "3: byte trocado faz a conferência falhar"

# --- 5: retenção ------------------------------------------------------------------------------------
printf 'falso\n' > "$tmp/falso"
semear() { nomes_no_destino copyto "$tmp/falso" "T:lastro-$1/manifesto"; }
mensais=()
for m in 2024{01..12} 2025{01..05}; do mensais+=("${m}15T100000Z"); done
diarias=()
for d in {01..10}; do diarias+=("202506${d}T100000Z"); done
diarias+=(20250610T120000Z)
for c in "${mensais[@]}" "${diarias[@]}"; do semear "$c"; done
printf 'alheio\n' > "$destino/foto.txt"
nomes_no_destino copyto "$tmp/falso" T:outra/coisa.txt
nomes_no_destino copyto "$tmp/falso" T:lastro-20200101T000000Z-nota/coisa.txt
nomes_no_destino copyto "$tmp/falso" T:lastro-20240115T100000Z/minha-nota.txt
sleep 1
exigir infra/copia.sh agora
nova=$(ultima_copia)
esperado=$(printf '%s\n' "$nova" 20250610T120000Z 202506{09,08,07,06,05,01}T100000Z \
  2025{05,04,03,02,01}15T100000Z 2024{12,11,10,09,08}15T100000Z | sort)
ficou=$(nomes_no_destino lsf -R --files-only T: | sed -nE 's|^lastro-([0-9]{8}T[0-9]{6}Z)/manifesto$|\1|p' | sort)
[[ $ficou == "$esperado" ]] || morre "retenção: $(diff <(echo "$esperado") <(echo "$ficou") | tr '\n' ' ')"
resto=$(nomes_no_destino lsf -R --files-only T:)
for alheio in outra/coisa.txt lastro-20200101T000000Z-nota/coisa.txt lastro-20240115T100000Z/minha-nota.txt; do
  grep -qx "$alheio" <<< "$resto" || morre "apagou arquivo alheio: $alheio"
done
[[ -f $destino/foto.txt ]] || morre "apagou arquivo alheio em claro"
grep -q "lastro-$parcial" <<< "$resto" && morre "a cópia parcial continuou depois de uma boa"
ok "5: retenção guarda 7 diárias, 4 semanais, 12 mensais e não toca no alheio"

# Manifesto que não sai: a cópia velha fica inteira, em vez de parecer completa sem conteúdo.
for c in 20230115T100000Z 20230215T100000Z; do
  semear "$c"
  nomes_no_destino copyto "$tmp/falso" "T:lastro-$c/banco.dump"
done
nomes_no_destino copyto "$tmp/falso" T:lastro-20230315T100000Z/banco.dump # sobra sem manifesto
echo 20230215T100000Z > "$tmp/presa"
sleep 1
saida=$(infra/copia.sh agora 2>&1) || morre "a exclusão que falhou invalidou a cópia nova: $saida"
printf '%s\n' "$saida" >> "$tmp/saidas.log"
resto=$(nomes_no_destino lsf -R --files-only T:)
grep -qx lastro-20230215T100000Z/manifesto <<< "$resto" || morre "o manifesto preso sumiu"
grep -qx lastro-20230215T100000Z/banco.dump <<< "$resto" || morre "apagou o conteúdo de uma cópia cujo manifesto ficou"
[[ $saida == *"não consegui apagar a cópia 20230215T100000Z"* ]] || morre "não avisou: $saida"
for c in 20230115 20230315; do
  if [[ $resto == *"lastro-${c}T100000Z/"* ]]; then morre "a retenção parou antes de apagar $c"; fi
done
rm "$tmp/presa"
sleep 1
exigir infra/copia.sh agora
if [[ $(nomes_no_destino lsf -R --files-only T:) == *lastro-20230215T100000Z/* ]]; then morre "a cópia presa não saiu depois"; fi
ok "manifesto que não sai preserva a cópia inteira, avisa e não invalida a nova"

# --- 7: sem cofre -----------------------------------------------------------------------------------
apagar_tudo
rm -rf "$destino" && mkdir "$destino"
instalar sem-cofre
conta
subir
entrar
pedir 201 POST /documentos '{"tipo":"registro","canal_id":1,"titulo":e["TITULO"],"conteudo":e["TEXTO"]}'
doc=$(json 'v["id"]')
exigir infra/copia.sh preparar "$destino"
cp segredos/copia_cifra_senha "$tmp/cifra_senha"
cp segredos/copia_cifra_sal "$tmp/cifra_sal"
kit > "$tmp/kit_tela2" || morre "kit sem cofre"
grep -E '^(destino|copia_senha|copia_sal|chave_unseal|chave_hmac|chave_recuperacao): ' "$tmp/kit_tela2" > "$tmp/kit2"
[[ $(wc -l < "$tmp/kit2") == 5 ]] || morre "kit sem cofre com linhas erradas"
exigir infra/copia.sh agora
boa=$(ultima_copia)
apagar_tudo
instalar sem-cofre
exigir infra/copia.sh restaurar ultima < "$tmp/kit2"
conta
subir
entrar
pedir 200 GET "/documentos/$doc"
[[ $(json 'v["conteudo"]') == "$TEXTO" ]] || morre "sem cofre: conteúdo restaurado difere"
ok "7: sem cofre também copia e restaura"

# --- acesso a servidores: aprovação de antes da cópia não volta a valer -------------------------------
export LASTRO_EXECUTOR_IMAGEM=${LASTRO_EXECUTOR_IMAGEM:-lastro-executor:0.1.0}
if docker image inspect "$LASTRO_EXECUTOR_IMAGEM" > /dev/null 2>&1; then
  sql() { docker compose exec -T postgres psql -XAtq -v ON_ERROR_STOP=1 -U postgres -d lastro <<< "$1"; }
  instalar_com_acessos() {
    exigir infra/preparar.sh
    echo COMPOSE_PROFILES=cofre,acessos > .env
  }
  apagar_tudo
  rm -rf "$destino" && mkdir "$destino"
  instalar_com_acessos
  conta
  subir
  exigir infra/acessos.sh
  exigir infra/iniciar-cofre.sh
  exigir docker compose stop executor
  pessoa=$(sql "INSERT INTO usuarios (login, nome, tipo) VALUES ('ana', 'ana', 'local') RETURNING id")
  ia=$(sql "INSERT INTO usuarios (login, nome, tipo) VALUES ('robo', 'robo', 'ia') RETURNING id")
  token=$(sql "INSERT INTO tokens (usuario_id, criado_por, nome, hash, expira_em) VALUES ($ia, $pessoa, 't', 'h', now() + interval '1 day') RETURNING id")
  pedidos=()
  for n in 1 2 3; do
    srv=$(sql "INSERT INTO servidores (nome, endereco, usuario, chave_host, sistema, credencial, criado_por)
      VALUES ('s$n', 'nao-existe', 'claude', 'ssh-ed25519 AAAA', 'linux', 'ssh1', $pessoa) RETURNING id")
    sql "INSERT INTO liberacoes_de_acesso (servidor_id, ia_id, liberado_por) VALUES ($srv, $ia, $pessoa)"
    pedidos+=("$(sql "INSERT INTO pedidos_de_acesso (servidor_id, ia_id, token_id, comando) VALUES ($srv, $ia, $token, 'id') RETURNING id")")
  done
  # pendente, aprovado e executando
  sql "UPDATE pedidos_de_acesso SET estado = 'aprovado', decidido_por = $pessoa WHERE id IN (${pedidos[1]}, ${pedidos[2]})"
  sql "UPDATE pedidos_de_acesso SET estado = 'executando', executor = 'x' WHERE id = ${pedidos[2]}"
  exigir infra/copia.sh preparar "$destino"
  kit > "$tmp/kit_tela3" || morre "kit com acessos"
  grep -E '^(destino|copia_senha|copia_sal|chave_unseal|chave_hmac|chave_recuperacao): ' "$tmp/kit_tela3" > "$tmp/kit3"
  exigir infra/copia.sh agora
  apagar_tudo
  instalar_com_acessos
  # Instalação vazia já de pé, com o executor junto: a restauração tem de pará-lo.
  exigir docker compose up -d --no-build postgres migrar executor
  ligado() { docker inspect -f '{{.State.StartedAt}}' "$(docker compose ps -q executor)"; }
  antes=$(ligado)
  exigir infra/copia.sh restaurar ultima < "$tmp/kit3"
  [[ $(ligado) != "$antes" ]] || morre "o executor ficou ligado durante a restauração"
  [[ $(sql "SELECT string_agg(estado, ',' ORDER BY id) FROM pedidos_de_acesso") == cancelado,cancelado,desconhecido ]] \
    || morre "pedidos restaurados: $(sql "SELECT string_agg(estado, ',' ORDER BY id) FROM pedidos_de_acesso")"
  [[ $(sql 'SELECT verificar_auditoria() IS NULL') == t ]] || morre "auditoria depois de encerrar os pedidos"
  [[ -s segredos/executor_secret_id ]] || morre "executor sem credencial do cofre depois de restaurar"
  sleep 5
  exigir docker compose logs --no-color executor
  [[ $(docker compose logs --no-color --since 3s executor 2>&1) != *"banco indisponível"* ]] || morre "o executor não entrou no banco restaurado"
  ok "com o perfil acessos: restaura, encerra os pedidos antigos e o executor volta a entrar"
else
  echo "PULADO restauração com o perfil acessos: sem a imagem $LASTRO_EXECUTOR_IMAGEM"
fi

# --- 8: nada sensível em argumentos, saídas, logs e unidades -----------------------------------------
guardar_segredos
exigir docker compose logs --no-color
touch "$tmp/parar"
sleep 1
if [[ ! -s $tmp/segredos.txt ]] || grep -qx '' "$tmp/segredos.txt"; then morre "lista de segredos vazia ou com linha vazia"; fi
for termo in MARCADOR-DA-AMOSTRA pg_dump 'copyto' 'raft snapshot save'; do
  grep -qF -- "$termo" "$tmp/ps.log" || morre "controle positivo: a amostra de ps não viu '$termo'"
done
for f in ps.log saidas.log unidades.log systemctl.log; do
  if grep -qFf "$tmp/segredos.txt" "$tmp/$f"; then morre "segredo em $f"; fi
  if grep -qE '(^|[^A-Za-z0-9])s\.[A-Za-z0-9]{24}' "$tmp/$f"; then morre "token do cofre em $f"; fi
done
ok "8: nada sensível em ps, saídas, logs ou unidades do systemd"

if command -v shellcheck > /dev/null; then
  shellcheck "$raiz"/infra/copia.sh "$raiz"/infra/iniciar-cofre.sh "$raiz"/testes/copia.sh
  ok "shellcheck limpo"
fi
echo "Aceite da cópia: completo."
