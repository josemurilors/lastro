#!/usr/bin/env bash
# Testa as regras do banco num Postgres descartável (contêiner removido ao sair).
set -euo pipefail
cd "$(dirname "$0")/.."

nome=lastro-teste-banco-$$
tmp=$(mktemp -d)
trap 'docker rm -fv "$nome" > /dev/null 2>&1 || true; rm -rf "$tmp"' EXIT
for s in postgres dono app copia; do printf 'teste-%s' "$s" > "$tmp/senha_$s"; done
chmod 755 "$tmp"
chmod 644 "$tmp"/*

docker run -d --name "$nome" --network none \
  -e POSTGRES_PASSWORD_FILE=/run/secrets/senha_postgres \
  -v "$tmp:/run/secrets:ro" \
  -v "$PWD/infra/postgres:/docker-entrypoint-initdb.d:ro" \
  -v "$PWD/migrations:/migrations:ro" \
  postgres:18.7 > /dev/null
# Só há TCP depois da inicialização terminar.
for _ in $(seq 60); do docker exec "$nome" pg_isready -q -h 127.0.0.1 -d lastro && break; sleep 1; done

entrar() { docker exec -i "$nome" psql -XtAq -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate -d lastro "$@"; }
q() { entrar -U "$1" -c "$2"; } # papel sql
dono() { q lastro_dono "$1"; }
app() { q lastro_app "$1"; }
passou=0
ok() { passou=$((passou + 1)); echo "ok   $1"; }
morre() { echo "FALHOU: $1" >&2; exit 1; }
igual() { [[ $2 == "$3" ]] || morre "$1: esperado '$3', veio '$2'"; ok "$1"; }
falha() { # nome papel sqlstate sql
  local saida
  if saida=$(q "$2" "$4" 2>&1); then morre "$1: deveria falhar"; fi
  grep -q "$3" <<< "$saida" || morre "$1: esperado $3, veio $saida"
  ok "$1"
}
rev() { # doc base [autor] [conteudo]
  echo "INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo)
        VALUES ($1, $2 + 1, $2, ${3:-1}, 'Impressão da rede', '${4:-conteúdo}')"
}

# Cópia sem migração nenhuma, para testar a 0004 sobre dados antigos.
q postgres "CREATE DATABASE antiga TEMPLATE lastro OWNER lastro_dono" > /dev/null
q postgres "CREATE DATABASE antiga6 TEMPLATE lastro OWNER lastro_dono" > /dev/null

for m in migrations/*.sql; do entrar -U lastro_dono --single-transaction -f "/$m" > /dev/null; done
ok "migration aplica como lastro_dono"

app "INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES (gen_random_uuid(), 'Ana', 'Ana', 'pessoa')"
app "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (1, 'doc', 1)"

# 1
app "$(rev 1 0)"
igual "1: revisão atualiza o documento" "$(app 'SELECT revisao_atual, titulo FROM documentos')" '1|Impressão da rede'
igual "1: busca sem acento" "$(app "SELECT count(*) FROM documentos WHERE busca @@ to_tsquery('pt_sem_acento', 'impressao')")" 1
igual "1: hash calculado no banco" "$(app 'SELECT hash = hash_revisao(r) AND length(sal) = 16 FROM revisoes r')" t
igual "1: auditoria guarda o hash da revisão" \
  "$(app "SELECT a.detalhes ->> 'hash' = encode(r.hash, 'hex') FROM revisoes r, auditoria a WHERE a.acao = 'documento.criado'")" t
falha "1: base velha dá DT409" lastro_app DT409 "$(rev 1 0)"
app "$(rev 1 1)"
app "INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo, restaurada_de)
     VALUES (1, 3, 2, 1, 't', 'c', 1)"
igual "1: audita criado, editado e restaurado" "$(app "SELECT string_agg(acao, ',' ORDER BY seq) FROM auditoria")" \
  'documento.criado,documento.editado,documento.restaurado'

# 2
falha "2: app sem UPDATE em revisoes" lastro_app 42501 "UPDATE revisoes SET conteudo = 'x'"
falha "2: app sem DELETE em revisoes" lastro_app 42501 'DELETE FROM revisoes'
falha "2: app sem UPDATE em documentos" lastro_app 42501 'UPDATE documentos SET liberado_ia = true'
falha "2: app sem DELETE em documentos" lastro_app 42501 'DELETE FROM documentos'
falha "2: app não escolhe revisao_atual" lastro_app 42501 "INSERT INTO documentos (canal_id, tipo, criado_por, revisao_atual) VALUES (1, 'doc', 1, 9)"
falha "2: app sem UPDATE em auditoria" lastro_app 42501 "UPDATE auditoria SET acao = 'x'"
falha "2: app sem DELETE em auditoria" lastro_app 42501 'DELETE FROM auditoria'
falha "2: app sem INSERT em auditoria" lastro_app 42501 "INSERT INTO auditoria VALUES (99, now(), 1, 'x', 'y', '{}', NULL, '')"
app 'SELECT arquivar_documento(1, 1, true)' > /dev/null
app 'SELECT arquivar_documento(1, 1, false)' > /dev/null
igual "2: arquivar e reativar auditam" \
  "$(app "SELECT string_agg(acao, ',' ORDER BY seq) FROM auditoria WHERE seq > 3")" 'documento.arquivado,documento.reativado'

# 3
app "SELECT auditar(1, 'sessao.entrou', 'usuario:1', '{\"b\": 1, \"a\": 2}')" > /dev/null
igual "3: seq contínuo e encadeado" "$(app 'SELECT bool_and(a.hash_anterior = p.hash) AND max(a.seq) = count(*) + 1
  FROM auditoria a JOIN auditoria p ON p.seq = a.seq - 1')" t

# 4
for sql in "UPDATE auditoria SET acao = 'x'" 'DELETE FROM auditoria' 'TRUNCATE auditoria'; do
  falha "4: lastro_dono barrado: ${sql%% *}" lastro_dono DT423 "$sql"
done

# 5
igual "5: cadeia íntegra devolve nada" "$(app 'SELECT verificar_auditoria()')" ''

# 6
falha "6: app não expurga" lastro_app 42501 "SELECT expurgar_revisoes(1, 1, 1, 1, 'm')"
falha "6: recusa a revisão atual" lastro_dono DT423 "SELECT expurgar_revisoes(1, 1, 3, 1, 'm')"
igual "5: revisões íntegras devolvem nada" "$(app 'SELECT * FROM verificar_revisoes()')" ''
hashes=$(app 'SELECT string_agg(encode(hash, $$hex$$), $$,$$ ORDER BY numero) FROM revisoes')
igual "6: expurga o intervalo" "$(dono "SELECT expurgar_revisoes(1, 1, 2, 1, 'senha no texto')")" 2
igual "6: troca os textos e apaga o sal" "$(app "SELECT count(*) FROM revisoes WHERE numero < 3
  AND titulo = '[expurgado]' AND conteudo = '[expurgado]' AND resumo = '[expurgado]'
  AND sal IS NULL AND expurgada_em IS NOT NULL")" 2
igual "6: mantém o hash" "$(app 'SELECT string_agg(encode(hash, $$hex$$), $$,$$ ORDER BY numero) FROM revisoes')" "$hashes"
igual "6: expurgo legítimo não é acusado" "$(app 'SELECT * FROM verificar_revisoes()')" ''
igual "6: audita o expurgo" "$(app "SELECT count(*) FROM auditoria WHERE acao = 'revisoes.expurgadas'")" 1

# 7
app "INSERT INTO segredos (rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por, responsavel_id)
     VALUES ('switch', 'senha', 'rede/switch', 'ti', ARRAY['\\xc0ffee'::bytea], 1, 1, 1)"
app "UPDATE segredos SET impressoes = impressoes || '\\xbeefcafe'::bytea, trocado_em = now()"
igual "7: criar e trocar auditam" \
  "$(app "SELECT string_agg(acao, ',' ORDER BY seq) FROM auditoria WHERE objeto LIKE 'segredo:%'")" 'segredo.criado,segredo.trocado'
igual "7: sem impressões na auditoria" \
  "$(app "SELECT count(*) FROM auditoria WHERE detalhes::text ~* 'c0ffee|beefcafe|impress[oõ]es'")" 0
igual "7: id opaco de 8 caracteres" "$(app 'SELECT length(id) FROM segredos')" 8

# 8
for sql in 'DELETE FROM usuarios' 'TRUNCATE usuarios CASCADE'; do
  falha "8: lastro_dono barrado: ${sql%% *} usuarios" lastro_dono DT423 "$sql"
done
falha "8: app sem DELETE em usuarios" lastro_app 42501 'DELETE FROM usuarios'
falha "8: app não altera ativo" lastro_app 42501 'UPDATE usuarios SET ativo = false'
falha "8: app não altera desativado_em" lastro_app 42501 'UPDATE usuarios SET desativado_em = now()'
igual "8: toda FK para usuarios é RESTRICT" \
  "$(dono "SELECT count(*) FILTER (WHERE confdeltype <> 'r'), count(*) > 0 FROM pg_constraint WHERE contype = 'f' AND confrelid = 'usuarios'::regclass")" '0|t'
falha "8: login ativo único sem caixa" lastro_app 23505 "INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES (gen_random_uuid(), 'ANA', 'x', 'pessoa')"
app "INSERT INTO usuarios (login, nome, tipo) VALUES ('local', 'local', 'local')"
app "INSERT INTO usuarios (login, nome, tipo) VALUES ('outra', 'x', 'local')"
ok "8: várias contas locais"
falha "8: login de conta local é único sem caixa" lastro_app 23505 "INSERT INTO usuarios (login, nome, tipo) VALUES ('OUTRA', 'x', 'local')"
app "UPDATE usuarios SET emergencia = true WHERE login = 'local'"
falha "8: só uma conta de emergência" lastro_app 23505 "UPDATE usuarios SET emergencia = true WHERE login = 'outra'"
falha "8: conta local não tem guid_ad" lastro_app 23514 "INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES (gen_random_uuid(), 'w', 'w', 'local')"
falha "8: pessoa exige guid_ad" lastro_app 23514 "INSERT INTO usuarios (login, nome, tipo) VALUES ('z', 'z', 'pessoa')"
app "SELECT definir_usuario_ativo(1, false, 'saiu')" > /dev/null
app "SELECT definir_usuario_ativo(1, false, 'de novo')" > /dev/null
igual "8: desativa e audita uma vez" "$(app "SELECT ativo, desativado_em IS NOT NULL,
  (SELECT count(*) FROM auditoria WHERE acao = 'usuario.desativado') FROM usuarios WHERE id = 1")" 'f|t|1'
falha "8: inativo não cria revisão" lastro_app DT403 "$(rev 1 3)"
app "INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES (gen_random_uuid(), 'ana', 'Outra Ana', 'pessoa')"
ok "8: login de inativo pode ser reaproveitado"
falha "8: reativar com login já em uso falha" lastro_app 23505 "SELECT definir_usuario_ativo(1, true, 'x')"
igual "8: autoria antiga continua" "$(app 'SELECT DISTINCT autor_id FROM revisoes')" 1

# 9
igual "9: SECURITY DEFINER com search_path e sem EXECUTE público" "$(dono "
  SELECT count(*) > 0, count(*) FILTER (WHERE coalesce(array_to_string(proconfig, ','), '') NOT LIKE 'search_path=%'
     OR EXISTS (SELECT FROM aclexplode(coalesce(proacl, acldefault('f', proowner))) WHERE grantee = 0))
  FROM pg_proc WHERE prosecdef AND pronamespace = 'public'::regnamespace")" 't|0'

# Concorrência: mesma base. A primeira segura a transação até a segunda estar bloqueada.
autor=$(app "SELECT id FROM usuarios WHERE nome = 'Outra Ana'")
app "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (1, 'doc', $autor)"
doc=$(app 'SELECT max(id) FROM documentos')
entrar -U lastro_app > "$tmp/a" 2>&1 <<SQL &
BEGIN; $(rev "$doc" 0 $autor); SELECT pg_sleep(3); COMMIT;
SQL
primeira=$!
for _ in $(seq 50); do
  [[ $(q postgres "SELECT count(*) FROM pg_stat_activity WHERE wait_event = 'PgSleep'") == 1 ]] && break
  sleep 0.1
done
falha "concorrência: a segunda recebe DT409" lastro_app DT409 "$(rev "$doc" 0 $autor)"
wait "$primeira" || morre "a primeira transação deveria passar: $(cat "$tmp/a")"
ok "concorrência: a primeira passa"

# Fontes × expurgo (docs/fontes.md): o vínculo para a revisão que está sendo expurgada não entra.
app "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (1, 'doc', $autor)"
com_fontes=$(app 'SELECT max(id) FROM documentos')
app "$(rev "$com_fontes" 0 $autor)"
app "$(rev "$com_fontes" 1 $autor)"
app "INSERT INTO fontes VALUES ($com_fontes, 2, $com_fontes, 1)"
dono "BEGIN; SELECT expurgar_revisoes($com_fontes, 1, 1, $autor, 'teste'); SELECT pg_sleep(3); COMMIT" > /dev/null &
primeira=$!
for _ in $(seq 50); do
  [[ $(q postgres "SELECT count(*) FROM pg_stat_activity WHERE wait_event = 'PgSleep'") == 1 ]] && break
  sleep 0.1
done
igual "fontes: com expurgo em andamento, o vínculo espera e não entra" \
  "$(app "WITH f AS (INSERT INTO fontes VALUES ($com_fontes, 2, $com_fontes, 1) ON CONFLICT DO NOTHING RETURNING 1) SELECT count(*) FROM f")" 0
wait "$primeira" || morre "o expurgo deveria passar"
igual "fontes: o expurgo apagou o vínculo que já existia" "$(app 'SELECT count(*) FROM fontes')" 0
falha "fontes: app não apaga" lastro_app 42501 'DELETE FROM fontes'
# Quem grava tem a auditoria e depois pede a revisão citada: o expurgo não pode inverter a ordem.
app "$(rev "$com_fontes" 2 $autor)"
entrar -U lastro_app > "$tmp/a" 2>&1 <<SQL &
BEGIN; SELECT auditar($autor, 'teste', 'ordem'); SELECT pg_sleep(3);
INSERT INTO fontes VALUES ($com_fontes, 3, $com_fontes, 2); COMMIT;
SQL
primeira=$!
for _ in $(seq 50); do
  [[ $(q postgres "SELECT count(*) FROM pg_stat_activity WHERE wait_event = 'PgSleep'") == 1 ]] && break
  sleep 0.1
done
igual "fontes: expurgo durante a gravação não trava os dois" \
  "$(dono "SELECT expurgar_revisoes($com_fontes, 2, 2, $autor, 'teste')")" 1
wait "$primeira" || morre "fontes: a gravação deveria passar: $(cat "$tmp/a")"
igual "fontes: o vínculo recém-gravado sai com o expurgo" "$(app 'SELECT count(*) FROM fontes')" 0

# Link × expurgo do destino: quem grava tem a auditoria e depois pede a página ligada (FK de links).
app "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (1, 'doc', $autor)"
destino=$(app 'SELECT max(id) FROM documentos')
app "$(rev "$destino" 0 $autor)"
app "$(rev "$destino" 1 $autor)"
app "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (1, 'doc', $autor)"
origem=$(app 'SELECT max(id) FROM documentos')
entrar -U lastro_app > "$tmp/a" 2>&1 <<SQL &
BEGIN; $(rev "$origem" 0 $autor); SELECT pg_sleep(3);
INSERT INTO links VALUES ($origem, 'destino', $destino); COMMIT;
SQL
primeira=$!
for _ in $(seq 50); do
  [[ $(q postgres "SELECT count(*) FROM pg_stat_activity WHERE wait_event = 'PgSleep'") == 1 ]] && break
  sleep 0.1
done
igual "links: expurgo do destino durante a gravação não trava os dois" \
  "$(dono "SELECT expurgar_revisoes($destino, 1, 1, $autor, 'teste')")" 1
wait "$primeira" || morre "links: a gravação deveria passar: $(cat "$tmp/a")"
ok "links: a gravação passa"

antes=$(app 'SELECT count(*) FROM auditoria')
pids=()
for i in $(seq 20); do
  app "BEGIN; SELECT auditar($autor, 'teste', 'n:$i'); SELECT pg_sleep(0.05); COMMIT" > /dev/null &
  pids+=($!)
done
for p in "${pids[@]}"; do wait "$p" || morre "auditoria concorrente falhou"; done
igual "auditoria concorrente grava tudo" "$(app 'SELECT count(*) FROM auditoria')" $((antes + 20))
igual "auditoria concorrente mantém a cadeia" "$(app 'SELECT verificar_auditoria()')" ''

app "SET timezone = 'Asia/Tokyo'; SELECT auditar($autor, 'teste', 'fuso')" > /dev/null
for fuso in UTC America/Cuiaba Asia/Kolkata; do
  igual "verificação no fuso $fuso" "$(app "SET timezone = '$fuso'; SET datestyle = 'SQL, DMY'; SELECT verificar_auditoria()")" ''
done

# Adulteração de revisões: cada caso é desfeito com ROLLBACK. Documento 1: revisões 1 e 2 expurgadas.
app "$(rev "$doc" 1 $autor)"
app "$(rev "$doc" 2 $autor)"
app "$(rev "$doc" 3 $autor)"
igual "revisões íntegras antes das adulterações" "$(app 'SELECT * FROM verificar_revisoes()')" ''
adulterada() { # nome doc numero sql
  igual "$1" "$(q postgres "BEGIN; SET LOCAL session_replication_role = replica; $4;
    SELECT * FROM verificar_revisoes(); ROLLBACK")" "$2|$3"
}
antiga="WHERE documento_id = $doc AND numero = 1"
for coluna in conteudo titulo resumo; do
  adulterada "acusa $coluna alterado" "$doc" 1 "UPDATE revisoes SET $coluna = 'outro' $antiga"
done
adulterada "acusa autor alterado" "$doc" 1 "UPDATE revisoes SET autor_id = 1 $antiga"
adulterada "acusa conteúdo e hash refeitos juntos" "$doc" 1 \
  "UPDATE revisoes SET conteudo = 'outro' $antiga; UPDATE revisoes r SET hash = hash_revisao(r) $antiga"
adulterada "acusa expurgo falso, sem evento" "$doc" 1 "UPDATE revisoes SET titulo = '[expurgado]',
  conteudo = '[expurgado]', resumo = '[expurgado]', sal = NULL, expurgada_em = now() $antiga"
adulterada "acusa autor trocado em revisão expurgada" 1 1 \
  "UPDATE revisoes SET autor_id = $autor WHERE documento_id = 1 AND numero = 1"
adulterada "acusa texto reposto em revisão expurgada" 1 2 \
  "UPDATE revisoes SET conteudo = 'outro' WHERE documento_id = 1 AND numero = 2"
adulterada "acusa revisão apagada" "$doc" 1 "DELETE FROM revisoes $antiga"

q postgres "SET session_replication_role = replica; UPDATE auditoria SET objeto = 'adulterado' WHERE seq = 3"
igual "adulteração por superusuário é detectada" "$(app 'SELECT verificar_auditoria()')" 3

# 0004 sobre dados antigos: canais hermes vão para o espaço IA sem perder documento nem histórico.
antiga() { docker exec -i "$nome" psql -XtAq -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate -U "$1" -d antiga "${@:2}"; }
for m in migrations/000[123]*.sql; do antiga lastro_dono --single-transaction -f "/$m" > /dev/null; done
antiga lastro_dono > /dev/null <<'SQL'
INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES (gen_random_uuid(), 'ana', 'Ana', 'pessoa');
INSERT INTO categorias (nome, grupo_leitura) VALUES ('Redes', 'rede');
INSERT INTO canais (categoria_id, nome, espaco, grupo_leitura) VALUES (2, 'resumos', 'hermes', 'outro'), (2, 'switches', 'humano', NULL), (1, 'resumos', 'hermes', NULL);
INSERT INTO documentos (canal_id, tipo, criado_por) VALUES (2, 'doc', 1), (3, 'doc', 1), (4, 'doc', 1);
INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo) VALUES (1, 1, 0, 1, 'a', 'a'), (2, 1, 0, 1, 'b', 'b'), (3, 1, 0, 1, 'c', 'c');
INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo) VALUES (1, 2, 1, 1, 'a', 'a2');
SQL
retrato="SELECT concat_ws('|', (SELECT count(*) FROM documentos), (SELECT count(*) FROM revisoes), (SELECT count(*) FROM canais),
  (SELECT count(*) FROM auditoria), (SELECT md5(string_agg(encode(hash, 'hex'), ',' ORDER BY documento_id, numero)) FROM revisoes),
  (SELECT string_agg(canal_id::text, ',' ORDER BY id) FROM documentos))"
antes=$(antiga postgres -c "$retrato")
antiga lastro_dono --single-transaction -f /migrations/0004_espacos.sql > /dev/null
igual "0004: contagens, hashes e canais dos documentos iguais" "$(antiga postgres -c "$retrato")" "$antes"
igual "0004: canais hermes vão para grupos de mesmo nome na IA, sem quem vê" \
  "$(antiga postgres -c "SELECT string_agg(concat_ws('/', g.espaco, g.nome, c.nome, coalesce(g.grupo_leitura, c.grupo_leitura, '-')), ' ' ORDER BY c.id) FROM canais c JOIN categorias g ON g.id = c.categoria_id")" \
  'humano/Geral/geral/- ia/Redes/resumos/- humano/Redes/switches/rede ia/Geral/resumos/-'
igual "0004: cadeia e revisões íntegras" "$(antiga postgres -c 'SELECT verificar_auditoria() IS NULL, (SELECT count(*) FROM verificar_revisoes())')" 't|0'
nega() { # nome sqlstate sql
  local saida
  if saida=$(antiga lastro_app -c "$3" 2>&1); then morre "$1: deveria falhar"; fi
  grep -q "$2" <<< "$saida" || morre "$1: esperado $2, veio $saida"
  ok "$1"
}
ia="(SELECT id FROM categorias WHERE espaco = 'ia' AND nome = 'Redes')"
nega "0004: grupo da IA sem quem vê" 23514 "UPDATE categorias SET grupo_leitura = 'x' WHERE espaco = 'ia'"
nega "0004: canal da IA sem quem vê" 23514 "INSERT INTO canais (categoria_id, nome, grupo_leitura) VALUES ($ia, 'z', 'x')"
nega "0004: canal não atravessa de espaço" 23514 "UPDATE canais SET categoria_id = $ia WHERE nome = 'switches'"
nega "0004: a API não muda o espaço de um grupo" 42501 "UPDATE categorias SET espaco = 'humano'"
if antiga lastro_dono -c "UPDATE categorias SET espaco = 'ia' WHERE nome = 'Geral'" > /dev/null 2>&1; then morre "0004: nem o dono muda o espaço"; fi
ok "0004: nem o dono muda o espaço"

# 0006 sobre dados antigos: ninguém ganha acesso; com o vínculo do AD confirmado, ninguém perde.
velha() { docker exec -i "$nome" psql -XtAq -v ON_ERROR_STOP=1 -U "$1" -d antiga6 "${@:2}"; }
for m in migrations/000[12345]*.sql; do velha lastro_dono --single-transaction -f "/$m" > /dev/null; done
velha lastro_dono > /dev/null <<'SQL'
INSERT INTO usuarios (guid_ad, login, nome, tipo) VALUES
  (gen_random_uuid(), 'ana', 'Ana', 'pessoa'), (gen_random_uuid(), 'beto', 'Beto', 'pessoa'),
  (gen_random_uuid(), 'fora', 'Fora', 'pessoa'), (NULL, 'local', 'Local', 'local');
INSERT INTO categorias (id, nome, grupo_leitura) OVERRIDING SYSTEM VALUE VALUES (10, 'Redes', 'rede'), (11, 'Aberta', NULL);
INSERT INTO categorias (id, nome, espaco) OVERRIDING SYSTEM VALUE VALUES (12, 'Notas', 'ia');
INSERT INTO canais (id, categoria_id, nome, grupo_leitura) OVERRIDING SYSTEM VALUE VALUES
  (10, 10, 'herda', NULL), (11, 10, 'dois', 'equipe'), (12, 11, 'livre', NULL), (13, 11, 'fechado', 'Rede'), (14, 12, 'ia', NULL);
INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, canal_id)
SELECT v.id, 'r', 't', v.id, v.grupo, 1, 1, v.canal FROM
  (VALUES ('aaaaaaaa', 'rede', 10), ('bbbbbbbb', 'equipe', 12), ('cccccccc', 'equipe', 13), ('dddddddd', 'rede', NULL)) v(id, grupo, canal);
SQL
# A regra antiga, por pessoa: os grupos do AD de cada uma contra o grupo de cada grupo de canais e canal.
velha lastro_dono > /dev/null <<'SQL'
CREATE TABLE ad_de (login text, grupo text);
INSERT INTO ad_de VALUES ('ana', 'rede'), ('ana', 'equipe'), ('beto', 'equipe'), ('fora', 'outros');
CREATE TABLE antes AS
SELECT u.id AS usuario, 'canal' AS tipo, c.id::text AS alvo
FROM usuarios u JOIN canais c ON true JOIN categorias g ON g.id = c.categoria_id
WHERE u.guid_ad IS NOT NULL AND g.espaco = 'humano'
  AND (g.grupo_leitura IS NULL OR EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(g.grupo_leitura)))
  AND (c.grupo_leitura IS NULL OR EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(c.grupo_leitura)));
INSERT INTO antes
SELECT u.id, 'segredo', s.id FROM usuarios u JOIN segredos s ON true
WHERE u.guid_ad IS NOT NULL
  AND EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(s.grupo_leitura))
  AND (s.canal_id IS NULL OR EXISTS (SELECT FROM antes x WHERE x.usuario = u.id AND x.tipo = 'canal' AND x.alvo = s.canal_id::text));
GRANT SELECT ON antes, ad_de TO lastro_app;
SQL
velha lastro_dono --single-transaction -f /migrations/0006_permissoes.sql > /dev/null
# Canal que a migração antiga criou para "geral" fica de fora da conta: era e segue aberto.
depois="SELECT u.id AS usuario, 'canal' AS tipo, n.canal_id::text AS alvo FROM usuarios u, niveis_de_canal(u.id) n
  JOIN canais c ON c.id = n.canal_id JOIN categorias g ON g.id = c.categoria_id
  WHERE u.tipo = 'pessoa' AND n.nivel > 0 AND g.espaco = 'humano'
  UNION ALL SELECT u.id, 'segredo', s FROM usuarios u, segredos_de(u.id) s WHERE u.tipo = 'pessoa'"
diferenca="SELECT (SELECT count(*) FROM (($depois) EXCEPT SELECT * FROM antes) g),
  (SELECT count(*) FROM (SELECT * FROM antes EXCEPT ($depois)) p)"
velha lastro_dono -c "UPDATE usuarios u SET conferido_em = now(),
  grupos_ad = ARRAY(SELECT md5(grupo)::uuid FROM ad_de a WHERE a.login = u.login) WHERE tipo = 'pessoa'" > /dev/null
pendente=$(velha lastro_app -c "$diferenca")
igual "0006: com o vínculo pendente, ninguém ganha" "${pendente%|*}" 0
[[ ${pendente#*|} -gt 0 ]] || morre "0006: o vínculo pendente deveria suspender o que era restrito"
velha lastro_dono -c "UPDATE equipe_ad SET guid = md5(lower(nome))::uuid" > /dev/null
igual "0006: confirmado o vínculo, ninguém ganha nem perde" "$(velha lastro_app -c "$diferenca")" '0|0'
igual "0006: a conta local vira a de emergência e o espaço IA fica sem lista" \
  "$(velha lastro_app -c "SELECT (SELECT login FROM usuarios WHERE emergencia), (SELECT count(*) FROM acessos a JOIN categorias g ON g.id = a.categoria_id WHERE g.espaco = 'ia')")" 'local|0'
igual "0006: cada segredo tem responsável e a cadeia segue íntegra" \
  "$(velha lastro_app -c "SELECT count(*) FILTER (WHERE responsavel_id IS NULL), verificar_auditoria() IS NULL FROM segredos")" '0|t'

echo "$passou verificações passaram."
