#!/usr/bin/env bash
# Aceite da etapa 1 de docs/acesso-a-servidores.md: banco, cofre e dois executores de verdade contra
# um contêiner Linux com sshd, numa instalação descartável e sem porta publicada.
# Requisitos: docker, openssl, python3 e ssh-keygen. Sem LASTRO_IMAGEM e LASTRO_EXECUTOR_IMAGEM, as
# imagens são construídas aqui e apagadas no fim. Leva uns 4 minutos depois da construção.
set -euo pipefail
cd "$(dirname "$0")/.."
base=$(mktemp -d)
inst=$base/i
export COMPOSE_PROJECT_NAME=lastro-acessos-teste COMPOSE_FILE=docker-compose.yml:alvo.yml COMPOSE_PROFILES=cofre
export AUTH_MODE='' LDAP_URL=''
alvo_imagem=lastro-acessos-alvo:teste-$$
construidas=()

limpar() {
  touch "$base/parar"
  if [[ -f $inst/docker-compose.yml ]]; then
    (cd "$inst" && COMPOSE_PROFILES=cofre,acessos docker compose down -v --remove-orphans > /dev/null 2>&1) || true
  fi
  docker rmi "$alvo_imagem" ${construidas[@]+"${construidas[@]}"} > /dev/null 2>&1 || true
  rm -rf "$base"
}
trap limpar EXIT
ok() { echo "ok   $1"; }
morre() {
  echo "FALHOU: $1" >&2
  docker compose logs --no-color --tail 20 executor >&2 || true
  exit 1
}
igual() { [[ $2 == "$3" ]] || morre "$1: esperado '$3', veio '$2'"; }

if [[ -z ${LASTRO_IMAGEM-} ]]; then
  export LASTRO_IMAGEM=lastro-acessos:teste-$$
  docker build -q -t "$LASTRO_IMAGEM" . > /dev/null
  construidas+=("$LASTRO_IMAGEM")
fi
if [[ -z ${LASTRO_EXECUTOR_IMAGEM-} ]]; then
  export LASTRO_EXECUTOR_IMAGEM=lastro-executor:teste-$$
  docker build -q --target executor -t "$LASTRO_EXECUTOR_IMAGEM" . > /dev/null
  construidas+=("$LASTRO_EXECUTOR_IMAGEM")
fi

mkdir "$inst" "$base/alvo"
cp -r docker-compose.yml Caddyfile infra "$inst/"
cat > "$base/alvo/Dockerfile" << 'FIM'
FROM debian:13.6-slim
RUN apt-get update && apt-get install -y --no-install-recommends openssh-server && rm -rf /var/lib/apt/lists/* \
    && useradd -m -s /bin/bash -p '*' claude && mkdir -p /run/sshd
CMD ["/usr/sbin/sshd", "-D", "-e"]
FIM
docker build -q -t "$alvo_imagem" "$base/alvo" > /dev/null
printf 'services:\n  alvo:\n    image: %s\n    networks: [acessos]\n' "$alvo_imagem" > "$inst/alvo.yml"
cd "$inst"

# Amostra os argumentos de todo processo, inclusive os dos contêineres, durante o roteiro inteiro.
(while [[ -d $base && ! -e $base/parar ]]; do ps -ewwo args=; sleep 0.05; done | awk '!visto[$0]++ { print; fflush() }' > "$base/ps.log") 2> /dev/null &

sql() { docker compose exec -T postgres psql -XAtq -v ON_ERROR_STOP=1 -U "$1" -d lastro <<< "$2"; } # papel sql
dono() { sql lastro_dono "$1"; }
app() { sql lastro_app "$1"; }
raiz_sql() { sql postgres "$1"; }
nega() { # nome papel trecho sql
  local saida
  if saida=$(sql "$2" "$4" 2>&1); then morre "$1: deveria falhar"; fi
  [[ $saida == *"$3"* ]] || morre "$1: esperado '$3', veio $saida"
}
alvo() { docker compose exec -T alvo sh -c "$1"; }
bao() { docker compose exec -T -e BAO_TOKEN openbao bao "$@"; }
entrar() { # prefixo dos arquivos de segredos/
  printf '{"role_id":"%s","secret_id":"%s"}' "$(< "segredos/${1}role_id")" "$(< "segredos/${1}secret_id")" \
    | docker compose exec -T openbao bao write -field=token auth/approle/login -
}

# --- instalação anterior, sem o perfil `acessos`, e depois a atualização ---------------------------
infra/preparar.sh > /dev/null
docker compose up -d --wait postgres > /dev/null 2>&1 || morre "banco não subiu"
raiz_sql "DROP ROLE lastro_executor" # volume criado antes desta versão
docker compose run --rm -T migrar > /dev/null || morre "migração sem o papel do executor"
docker compose up -d --no-deps openbao > /dev/null 2>&1
infra/iniciar-cofre.sh > /dev/null || morre "cofre sem o perfil"
[[ ! -s segredos/executor_secret_id ]] || morre "credencial do executor criada sem o perfil"
ok "sem o perfil acessos: migra sem o papel e o cofre fica como antes"

export COMPOSE_PROFILES=cofre,acessos
infra/acessos.sh || morre "infra/acessos.sh"
infra/acessos.sh || morre "infra/acessos.sh de novo"
infra/iniciar-cofre.sh > /dev/null || morre "iniciar-cofre.sh em instalação já inicializada"
[[ -s segredos/executor_secret_id && ! -e segredos/token_root ]] || morre "credencial do executor"
[[ $(infra/iniciar-cofre.sh) == *"nada a fazer"* ]] || morre "iniciar-cofre.sh não é repetível"
[[ $(docker compose exec -T openbao cat /openbao/config/config.hcl) != *disable_unauthed* ]] \
  || morre "o cofre ficou com a geração de root aberta"
ok "atualização: papel, mount e AppRole criados; rodar de novo não faz nada"

docker compose up -d --no-build alvo > /dev/null 2>&1 || morre "alvo não subiu"
ssh-keygen -q -t ed25519 -N '' -C '' -f "$base/chave"
alvo 'install -d -m 700 -o claude -g claude /home/claude/.ssh && cat > /home/claude/.ssh/authorized_keys && chown claude: /home/claude/.ssh/authorized_keys' < "$base/chave.pub"
chave_do_host() { alvo 'cat /etc/ssh/ssh_host_ed25519_key.pub' | awk '{print $1" "$2}'; }

# --- 2: cada credencial do cofre faz só a sua parte ------------------------------------------------
json_chave() { python3 -I -c 'import json,sys; print(json.dumps({"data":{"valor":open(sys.argv[1]).read()}}))' "$base/chave"; }
recusado() { # nome token comando...
  local saida nome=$1 token=$2
  shift 2
  if saida=$(BAO_TOKEN=$token bao "$@" 2>&1 <<< '{"data":{"valor":"x"}}'); then morre "$nome: deveria dar 403"; fi
  [[ $saida == *"403"* ]] || morre "$nome: $saida"
}
api=$(entrar '')
for caminho in ssh1 ssh2; do
  json_chave | BAO_TOKEN=$api bao write "maquinas/data/$caminho" - > /dev/null || morre "a API não gravou a chave"
done
printf '{"data":{"valor":"x"}}' | BAO_TOKEN=$api bao write segredos/data/teste - > /dev/null
recusado "API lendo maquinas/" "$api" read maquinas/data/ssh1
recusado "API sobrescrevendo maquinas/" "$api" write maquinas/data/ssh1 -
executor=$(entrar executor_)
BAO_TOKEN=$executor bao read maquinas/data/ssh1 > /dev/null || morre "o executor não leu a chave"
recusado "executor gravando" "$executor" write maquinas/data/ssh3 -
recusado "executor lendo segredos/" "$executor" read segredos/data/teste
unset api executor
ok "2: API só grava em maquinas/; executor só lê maquinas/ e não lê segredos/"

# --- cadastro ---------------------------------------------------------------------------------------
novo_usuario() { dono "INSERT INTO usuarios (login, nome, tipo) VALUES ('$1', '$1', '$2') RETURNING id"; }
pessoa=$(novo_usuario ana local)
ia=$(novo_usuario robo ia)
ia2=$(novo_usuario robo2 ia)
novo_token() { dono "INSERT INTO tokens (usuario_id, criado_por, nome, hash, expira_em) VALUES ($1, $pessoa, 't', '$2', now() + interval '1 day') RETURNING id"; }
token=$(novo_token "$ia" h1)
token_fraco=$(novo_token "$ia" h2)
token2=$(novo_token "$ia2" h3)
chave_host=$(chave_do_host)
novo_servidor() { # nome
  app "INSERT INTO servidores (nome, endereco, porta, usuario, chave_host, sistema, descricao, credencial, criado_por)
       VALUES ('$1', 'alvo', 22, 'claude', '$chave_host', 'linux', 'teste', 'ssh1', $pessoa) RETURNING id"
}
liberar() { app "INSERT INTO liberacoes_de_acesso (servidor_id, ia_id, liberado_por) VALUES ($1, $2, $pessoa)"; }
srv=$(novo_servidor web)
srv_endereco=$(novo_servidor muda-endereco)
srv_credencial=$(novo_servidor muda-credencial)
for s in $srv $srv_endereco $srv_credencial; do liberar "$s" "$ia"; done
liberar "$srv" "$ia2"

pedir() { # servidor comando [ia token]
  app "INSERT INTO pedidos_de_acesso (servidor_id, ia_id, token_id, comando)
       VALUES ($1, ${3:-$ia}, ${4:-$token}, \$cmd\$$2\$cmd\$) RETURNING id"
}
aprovar() { app "UPDATE pedidos_de_acesso SET estado = 'aprovado', decidido_por = $pessoa WHERE id = $1"; }
campo() { dono "SELECT coalesce($2::text, '') FROM pedidos_de_acesso WHERE id = $1"; }
esperar() { # id [segundos]
  for _ in $(seq $((${2:-30} * 2))); do
    case $(campo "$1" estado) in pendente | aprovado | executando) sleep 0.5 ;; *) return ;; esac
  done
  morre "pedido $1 parado em $(campo "$1" estado)"
}
rodar() { # comando [segundos] -> id em $p
  p=$(pedir "$srv" "$1")
  aprovar "$p"
  esperar "$p" "${2:-30}"
}
subir() { docker compose up -d --no-build --no-deps --scale executor=2 executor > /dev/null 2>&1 || morre "executores"; }

# --- caminho normal e privilégios -------------------------------------------------------------------
subir
rodar 'echo olá; echo ruim >&2; exit 3'
igual "comando simples" "$(campo $p "concat_ws('|', estado, codigo_saida, btrim(saida, E'\\n'), btrim(erro, E'\\n'), cortado)")" 'concluido|3|olá|ruim|f'
usado=$p
# Quem reclama é o shell do servidor: o texto chegou lá como comando, não como opção do ssh.
rodar '-oProxyCommand=touch /tmp/virou-opcao'
[[ $(campo $p codigo_saida) != 0 && $(campo $p erro) == bash:* ]] || morre "comando com cara de opção: $(campo $p erro)"
for c in $(docker compose ps -q executor); do
  [[ -z $(docker exec "$c" ls /tmp) ]] || morre "sobrou arquivo no /tmp do executor"
done
rodar "head -c 200000 /dev/zero | tr '\\0' a"
igual "saída cortada em 64 KB" "$(campo $p "concat_ws('|', estado, length(saida), cortado)")" 'concluido|65536|t'
ok "executa, devolve código, saída e erro, corta em 64 KB e apaga a chave"

for consulta in "SELECT * FROM servidores" "SELECT comando FROM pedidos_de_acesso" "SELECT rotulo FROM segredos" \
  "SELECT * FROM tokens" "UPDATE pedidos_de_acesso SET estado = 'aprovado'" "SELECT auditar(NULL, 'x', 'y')" "SELECT acessos_conceder()"; do
  nega "privilégio do executor: $consulta" lastro_executor "permission denied" "$consulta"
done
igual "funções privilegiadas do executor" "$(raiz_sql "SELECT string_agg(proname, ',' ORDER BY proname) FROM pg_proc
  WHERE prosecdef AND pronamespace = 'public'::regnamespace AND prorettype <> 'trigger'::regtype
  AND has_function_privilege('lastro_executor', oid, 'EXECUTE') AND proname LIKE 'acesso%' AND proname <> 'acesso_impedimento'")" \
  'acesso_abandonados,acesso_concluir,acesso_limpar,acesso_reservar'
nega "a API não grava resultado" lastro_app "permission denied" "UPDATE pedidos_de_acesso SET saida = 'x' WHERE id = $usado"
ok "papel do executor: só as quatro funções e as impressões"

# --- 4: nada fora de uma aprovação válida executa ----------------------------------------------------
docker compose stop executor > /dev/null 2>&1
marca() { echo "echo $1 >> marcas"; }
pendente=$(pedir "$srv" "$(marca pendente)")
recusado_=$(pedir "$srv" "$(marca recusado)")
app "UPDATE pedidos_de_acesso SET estado = 'recusado', decidido_por = $pessoa WHERE id = $recusado_"
vencido=$(pedir "$srv" "$(marca vencido)")
aprovar "$vencido"
raiz_sql "SET session_replication_role = replica; UPDATE pedidos_de_acesso SET decidido_em = now() - interval '11 minutes' WHERE id = $vencido"
revogado=$(pedir "$srv" "$(marca revogado)" "$ia" "$token_fraco")
aprovar "$revogado"
app "UPDATE tokens SET revogado_em = now() WHERE id = $token_fraco"
sem_liberacao=$(pedir "$srv" "$(marca sem-liberacao)" "$ia2" "$token2")
aprovar "$sem_liberacao"
sem_liberacao2=$(pedir "$srv" "$(marca sem-liberacao2)" "$ia2" "$token2")
app "DELETE FROM liberacoes_de_acesso WHERE servidor_id = $srv AND ia_id = $ia2"
igual "retirar a IA cancela o aprovado e o pendente" "$(campo "$sem_liberacao" estado),$(campo "$sem_liberacao2" estado)" cancelado,cancelado
# --- 10: o cadastro muda depois da aprovação
endereco=$(pedir "$srv_endereco" "$(marca endereco)")
aprovar "$endereco"
app "UPDATE servidores SET endereco = 'alvo.' WHERE id = $srv_endereco"
credencial=$(pedir "$srv_credencial" "$(marca credencial)")
aprovar "$credencial"
app "UPDATE servidores SET credencial = 'ssh2' WHERE id = $srv_credencial"

bom=$(pedir "$srv" "$(marca bom)")
nega "IA não aprova" lastro_app "só uma pessoa" "UPDATE pedidos_de_acesso SET estado = 'aprovado', decidido_por = $ia WHERE id = $bom"
aprovar "$bom"
for e in executando cancelado; do
  [[ $e == cancelado ]] || nega "a API não executa" lastro_app "a API não executa" "UPDATE pedidos_de_acesso SET estado = '$e' WHERE id = $bom"
done
nega "comando imutável" lastro_dono "não permitida" "UPDATE pedidos_de_acesso SET comando = 'rm -rf /', estado = 'cancelado' WHERE id = $bom"
nega "comando imutável sem mudar estado" lastro_dono "não muda" "UPDATE pedidos_de_acesso SET comando = 'rm -rf /' WHERE id = $bom"
nega "aprovação imutável" lastro_dono "não muda" "UPDATE pedidos_de_acesso SET decidido_em = now() + interval '1 day' WHERE id = $vencido"
nega "vencido não começa" lastro_dono "venceu" "UPDATE pedidos_de_acesso SET estado = 'executando' WHERE id = $vencido"
nega "já usado não volta" lastro_dono "não permitida" "UPDATE pedidos_de_acesso SET estado = 'aprovado', decidido_por = $pessoa WHERE id = $usado"
nega "recusado não é aprovado" lastro_app "não permitida" "UPDATE pedidos_de_acesso SET estado = 'aprovado', decidido_por = $pessoa WHERE id = $recusado_"
nega "pedido não se apaga" lastro_dono "não é permitido" "DELETE FROM pedidos_de_acesso WHERE id = $bom"
nega "sem liberação como inexistente" lastro_app "servidor inexistente" \
  "INSERT INTO pedidos_de_acesso (servidor_id, ia_id, token_id, comando) VALUES ($srv, $ia2, $token2, 'id')"
nega "inexistente" lastro_app "servidor inexistente" \
  "INSERT INTO pedidos_de_acesso (servidor_id, ia_id, token_id, comando) VALUES (999, $ia2, $token2, 'id')"

subir
esperar "$bom"
for x in $vencido $revogado $sem_liberacao; do esperar "$x"; done
sleep 3
igual "estados" "$(dono "SELECT string_agg(estado, ',' ORDER BY id) FROM pedidos_de_acesso WHERE id IN ($pendente, $recusado_, $vencido, $revogado, $sem_liberacao, $endereco, $credencial, $bom)")" \
  'pendente,recusado,cancelado,cancelado,cancelado,cancelado,cancelado,concluido'
igual "só o aprovado e válido rodou" "$(alvo 'cat /home/claude/marcas')" bom
ok "4: pendente, recusado, vencido, revogado, sem liberação, alterado e usado não executam"
ok "10: trocar o endereço ou a credencial depois da aprovação impede a execução"

# --- 5: host key trocada ----------------------------------------------------------------------------
alvo 'rm /etc/ssh/ssh_host_* && ssh-keygen -A > /dev/null && kill -HUP 1'
sleep 2
rodar "$(marca host-trocado)"
igual "5: estado" "$(campo $p "concat_ws('|', estado, codigo_saida)")" 'falhou|255'
[[ $(campo $p erro) == *[Hh]ost\ key* ]] || morre "5: não foi a identidade: $(campo $p erro)"
igual "5: nada rodou" "$(alvo 'cat /home/claude/marcas')" bom
chave_host=$(chave_do_host)
app "UPDATE servidores SET chave_host = '$chave_host' WHERE id = $srv"
rodar true
igual "5: com a identidade nova cadastrada" "$(campo $p estado)" concluido
ok "5: identidade do servidor trocada não conecta"

# --- queda da conexão e código 255 ------------------------------------------------------------------
p=$(pedir "$srv" 'echo ini >> queda; sleep 20; echo fim >> queda')
aprovar "$p"
for _ in $(seq 30); do alvo 'test -s /home/claude/queda' && break; sleep 0.5; done
alvo 'for p in /proc/[0-9]*; do case $(tr "\0" " " < $p/cmdline 2> /dev/null) in "sshd-session: claude"*) kill -9 ${p#/proc/} ;; esac; done; true'
esperar "$p" 15
igual "conexão derrubada no meio" "$(campo "$p" "concat_ws('|', estado, codigo_saida)")" 'desconhecido|255'
rodar 'exit 255'
igual "comando que sai com 255" "$(campo "$p" "concat_ws('|', estado, codigo_saida)")" 'desconhecido|255'
ok "255 depois de enviar o comando vira resultado desconhecido"

# --- 9: sem auditoria, nada executa -----------------------------------------------------------------
raiz_sql "CREATE FUNCTION teste_sem_auditoria() RETURNS trigger LANGUAGE plpgsql AS \$f\$ BEGIN RAISE EXCEPTION 'auditoria indisponível'; END \$f\$;
  CREATE TRIGGER teste_sem_auditoria BEFORE INSERT ON auditoria FOR EACH ROW WHEN (NEW.acao = 'pedido.iniciado') EXECUTE FUNCTION teste_sem_auditoria()"
p=$(pedir "$srv" "$(marca auditado)")
aprovar "$p"
sleep 5
igual "9: continua aprovado" "$(campo $p estado)" aprovado
igual "9: nada rodou" "$(alvo 'cat /home/claude/marcas')" bom
raiz_sql "DROP TRIGGER teste_sem_auditoria ON auditoria; DROP FUNCTION teste_sem_auditoria()"
esperar "$p"
igual "9: com a auditoria de volta" "$(campo $p estado)" concluido
igual "auditoria com IA, pessoa, servidor e hash" "$(dono "SELECT count(*) FILTER (WHERE detalhes ?& ARRAY['ia_id', 'pessoa_id', 'servidor_id', 'comando_sha256']),
  string_agg(acao, ',' ORDER BY seq), verificar_auditoria() IS NULL FROM auditoria WHERE objeto = 'pedido:$p'")" \
  '4|pedido.criado,pedido.aprovado,pedido.iniciado,pedido.encerrado|t'
ok "9: sem auditoria nada executa; com ela, pedido, aprovação, início e fim ficam gravados"

# --- 11: dois executores ----------------------------------------------------------------------------
igual "há dois executores" "$(docker compose ps -q executor | wc -l)" 2
entradas() { docker compose logs --no-color alvo 2>&1 | grep -c 'Accepted publickey' || true; }
antes=$(entradas)
rodar 'echo x >> unico; sleep 2'
sleep 2
igual "11: uma conexão só" "$(($(entradas) - antes))" 1
igual "11: rodou uma vez" "$(alvo 'wc -l < /home/claude/unico')" 1
fila=()
for _ in 1 2 3; do fila+=("$(pedir "$srv" 'echo ini >> ordem; sleep 2; echo fim >> ordem')"); done
for x in "${fila[@]}"; do aprovar "$x"; done
for x in "${fila[@]}"; do esperar "$x"; done
igual "um por vez em cada servidor" "$(alvo 'cat /home/claude/ordem' | tr '\n' ' ')" 'ini fim ini fim ini fim '
ok "11: dois executores, um só conecta; um comando por vez no servidor"

# --- 7: executor morto no meio ----------------------------------------------------------------------
p=$(pedir "$srv" 'echo ini >> meio; sleep 25; echo fim >> meio')
aprovar "$p"
for _ in $(seq 30); do alvo 'test -s /home/claude/meio' && break; sleep 0.5; done
sleep 8
igual "7: o executor vivo não marca o alheio como morto" "$(campo $p estado)" executando
for e in concluido falhou desconhecido; do
  nega "a API não encerra o que está rodando" lastro_app "a API não executa" "UPDATE pedidos_de_acesso SET estado = '$e' WHERE id = $p"
done
dono_do_pedido=$(campo $p executor)
docker kill "${dono_do_pedido%-*}" > /dev/null
esperar "$p" 15
igual "7: resultado desconhecido" "$(campo $p estado)" desconhecido
docker start "${dono_do_pedido%-*}" > /dev/null
sleep 20
igual "7: não repetiu" "$(alvo 'grep -c ini /home/claude/meio')" 1
igual "7: continua desconhecido" "$(campo $p estado)" desconhecido
ok "7: matar o executor não repete o comando"

# --- prazo de 60 s ----------------------------------------------------------------------------------
inicio=$SECONDS
rodar 'echo antes; sleep 90' 80
((SECONDS - inicio >= 59 && SECONDS - inicio < 75)) || morre "prazo: $((SECONDS - inicio)) s"
igual "prazo" "$(campo $p "concat_ws('|', estado, btrim(saida, E'\\n'))")" 'desconhecido|antes'
ok "60 s: o comando longo é abandonado como resultado desconhecido"

# --- 1: a chave e a senha não aparecem --------------------------------------------------------------
# Senha falsa montada em partes, com a impressão que a API gravaria.
senha="Falsa-$(openssl rand -hex 6)-x9"
impressao=$(SENHA=$senha python3 -I -c 'import hmac,os; print(hmac.new(open("segredos/chave_hmac","rb").read().strip(), os.environ["SENHA"].lower().encode(), "sha256").hexdigest())')
dono "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por, responsavel_id)
      VALUES ('0a1b2c3d', 'r', 'senha', '0a1b2c3d', 'ti', ARRAY[decode('$impressao', 'hex')], $pessoa, $pessoa, $pessoa)"
alvo 'cat > /home/claude/senha.txt' <<< "$senha"
rodar 'echo visto; cat senha.txt >&2'
igual "saída com senha" "$(campo $p "concat_ws('|', estado, saida IS NULL, erro IS NULL, falha)")" \
  'concluido|t|t|saída retida: tinha uma senha ou chave'
# Cada comando escreve a senha de um jeito que, sem limpar, o filtro não reconheceria.
partir='s=$(cat senha.txt); m=${s%????}; f=${s#"$m"};'
for forma in "printf '\033[31m%s\033[0m\n' \"\$s\"" "printf 'abc\033[1m%s\n' \"\$s\"" \
  "printf '%s\033%s\n' \"\$m\" \"\$f\"" "printf '%s\033[1m%s\n' \"\$m\" \"\$f\"" "printf '%s\0%s\n' \"\$m\" \"\$f\"" \
  "printf '%s\377%s\n' \"\$m\" \"\$f\"" "printf '%s\r%s\n' \"\$m\" \"\$f\"" "printf '%s\033]0;t\007%s\n' \"\$m\" \"\$f\" >&2"; do
  rodar "$partir $forma"
  igual "senha disfarçada: $forma" "$(campo "$p" "concat_ws('|', estado, saida IS NULL, erro IS NULL, falha)")" \
    'concluido|t|t|saída retida: tinha uma senha ou chave'
done
rodar "printf 'a\033[32mverde\033[0m\r\nb\rc\n'"
igual "sem controles e sem emendar linhas" "$(campo "$p" "replace(saida, E'\\n', '/')")" 'averde/b/c/'
# A leitura para no 8º caractere da senha; tirar os códigos de cor não pode trazer esse pedaço.
rodar "printf '\033[0m%.0s' \$(seq 18882); cat senha.txt"
igual "pedaço de senha no fim da leitura" "$(campo "$p" "concat_ws('|', estado, cortado, position('${senha:0:8}' in coalesce(saida, '')))")" 'concluido|t|0'
ok "saída limpa de ANSI e controles antes do filtro e do banco"
rodar "head -c 30000 /dev/zero | tr '\\0' '\\377'"
igual "cortado ao encurtar" "$(campo "$p" "concat_ws('|', estado, cortado, octet_length(saida) <= 65536)")" 'concluido|t|t'
ok "cortado marca também o corte feito depois da leitura"
raiz_sql "REVOKE SELECT (impressoes) ON segredos FROM lastro_executor"
p=$(pedir "$srv" "$(marca sem-filtro)")
aprovar "$p"
esperar "$p"
igual "filtro quebrado não executa" "$(campo $p "concat_ws('|', estado, saida IS NULL)")" 'falhou|t'
dono "SELECT acessos_conceder()" > /dev/null
ok "saída com senha é retida; sem filtro, nada é gravado"

# Os dois últimos corpos da chave OpenSSH são a parte privada (os primeiros repetem a pública).
grep -v '^-' "$base/chave" | tail -2 > "$base/privada"
{ cat "$base/privada"; echo "$senha"; } > "$base/procurado"
for i in $(docker compose ps -aq); do docker inspect "$i"; done > "$base/inspect.log"
docker compose logs --no-color > "$base/logs.log" 2>&1
docker compose exec -T postgres pg_dump -U postgres lastro > "$base/banco.log"
docker compose exec -T openbao sh -c 'cat /openbao/logs/auditoria.log*' > "$base/cofre.log"
grep -qFf "$base/privada" "$base/chave" || morre "controle positivo: a busca não acha a chave"
grep -q 'echo visto' "$base/banco.log" || morre "controle positivo: o dump não tem os pedidos"
grep -q 'sshd' "$base/ps.log" || morre "controle positivo: a amostra de ps não viu os contêineres"
for f in inspect logs banco cofre ps; do
  if grep -qFf "$base/procurado" "$base/$f.log"; then morre "1: chave ou senha em $f"; fi
done
no_alvo=$(docker compose exec -T alvo grep -rlFf /dev/stdin /home /tmp /var /etc /run < "$base/privada" || true)
igual "1: chave privada no destino" "$no_alvo" ""
for c in $(docker compose ps -q executor); do
  [[ -z $(docker exec "$c" ls /tmp) ]] || morre "sobrou arquivo no /tmp do executor"
done
ok "1: chave e senha fora de logs, inspect, argumentos, banco, auditoria do cofre e destino"

marcas=$(alvo 'cat /home/claude/marcas')
rodar "echo $senha >> marcas"
igual "comando com senha" "$(campo $p "concat_ws('|', estado, falha)")" 'falhou|recusado: o comando tem uma senha ou chave'
igual "comando com senha não rodou" "$(alvo 'cat /home/claude/marcas')" "$marcas"
ok "comando com senha cadastrada é recusado no executor"

# --- saída apagada após 24 h e AUTH_MODE=none -------------------------------------------------------
raiz_sql "SET session_replication_role = replica; UPDATE pedidos_de_acesso SET terminado_em = now() - interval '25 hours' WHERE id = $usado"
sleep 3
igual "24 h" "$(campo $usado "concat_ws('|', estado, saida IS NULL, erro IS NULL)")" 'concluido|t|t'
ok "a saída é apagada após 24 h"
if saida=$(timeout 60 docker compose run --rm --no-deps -T -e AUTH_MODE=none executor 2>&1); then morre "subiu com AUTH_MODE=none"; fi
[[ $saida == *"desligado com AUTH_MODE=none"* ]] || morre "AUTH_MODE=none: $saida"
ok "desligado com AUTH_MODE=none"
# --- medida do filtro: 64 KB + 64 KB de palavras curtas e 1.000 segredos (informa, não reprova) ------
dono "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por, responsavel_id)
      SELECT to_hex(n + 268435456), 'r', 'senha', 'm' || n, 'ti', ARRAY[sha256(int4send(n))], $pessoa, $pessoa, $pessoa FROM generate_series(1, 1000) n" > /dev/null
for formato in '%x ' '\033[1m%x\033[0m '; do
  gera="awk 'BEGIN { for (i = 0; i < 30000; i++) printf \"$formato\", i }' | head -c 65536"
  rodar "$gera; $gera >&2" 60
  igual "medida" "$(campo "$p" "concat_ws('|', estado, saida IS NOT NULL)")" 'concluido|t'
  echo "medida ($formato): $(campo "$p" "round(extract(epoch FROM terminado_em - iniciado_em), 2)") s do início ao fim"
done
echo "Aceite do acesso a servidores (etapa 1): completo."
