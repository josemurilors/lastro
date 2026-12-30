#!/usr/bin/env bash
# 0006 sobre dados antigos ao acaso. Ninguém ganha; com o vínculo confirmado, ninguém perde.
# Uso: testes/migracao.sh [rodadas]. Contêiner descartável, sem rede.
set -euo pipefail
cd "$(dirname "$0")/.."
rodadas=${1:-150}
nome=lastro-teste-migracao-$$
tmp=$(mktemp -d)
trap 'docker rm -fv "$nome" > /dev/null 2>&1 || true; rm -rf "$tmp"' EXIT
for s in postgres dono app copia; do printf 'teste-%s' "$s" > "$tmp/senha_$s"; done
chmod 755 "$tmp"; chmod 644 "$tmp"/*
docker run -d --name "$nome" --network none -e POSTGRES_PASSWORD_FILE=/run/secrets/senha_postgres \
  -v "$tmp:/run/secrets:ro" -v "$PWD/infra/postgres:/docker-entrypoint-initdb.d:ro" \
  -v "$PWD/migrations:/migrations:ro" postgres:18.7 > /dev/null
for _ in $(seq 60); do docker exec "$nome" pg_isready -q -h 127.0.0.1 -d lastro && break; sleep 1; done
p() { local u=$1 b=$2; shift 2; docker exec -i "$nome" psql -XtAq -v ON_ERROR_STOP=1 -U "$u" -d "$b" "$@"; }

p postgres postgres -c "CREATE DATABASE base5 TEMPLATE lastro OWNER lastro_dono"
for m in migrations/000[12345]*.sql; do p lastro_dono base5 --single-transaction -f "/$m" > /dev/null; done

total=0 pendente_perde=0
for r in $(seq "$rodadas"); do
  p postgres postgres -c "DROP DATABASE IF EXISTS r" -c "CREATE DATABASE r TEMPLATE base5 OWNER lastro_dono"
  { echo "SELECT setseed($r::float8 / ($rodadas + 1));"; cat <<'SQL'
-- Nomes de grupo do AD com caixa, acento e espaço variados.
CREATE TABLE nomes (n int, nome text);
INSERT INTO nomes SELECT row_number() OVER (), x FROM unnest(ARRAY['rede','Rede','REDE','equipe','ti','área','ÁREA','Administradores','rede ','só-leitura']) x;
CREATE FUNCTION um_grupo(p int) RETURNS text LANGUAGE sql VOLATILE AS $$ SELECT nome FROM nomes ORDER BY random() + p * 0 LIMIT 1 $$;
INSERT INTO usuarios (guid_ad, login, nome, tipo, administrador)
  SELECT gen_random_uuid(), 'u' || n, 'u' || n, 'pessoa', random() < 0.2 FROM generate_series(1, 9) n;
INSERT INTO usuarios (login, nome, tipo) VALUES ('local', 'Local', 'local');
CREATE TABLE ad_de AS SELECT u.login, lower(x.nome) AS grupo FROM usuarios u, nomes x WHERE u.guid_ad IS NOT NULL AND random() < 0.2;
INSERT INTO categorias (id, nome, grupo_leitura) OVERRIDING SYSTEM VALUE
  SELECT 10 + n, 'g' || n, CASE WHEN random() < 0.6 THEN um_grupo(n) END FROM generate_series(1, 5) n;
INSERT INTO categorias (id, nome, espaco) OVERRIDING SYSTEM VALUE VALUES (20, 'ia', 'ia');
INSERT INTO canais (id, categoria_id, nome, grupo_leitura) OVERRIDING SYSTEM VALUE
  SELECT 100 + n, c, 'c' || n, CASE WHEN c <> 20 AND random() < 0.5 THEN um_grupo(n) END
  FROM (SELECT n, CASE WHEN random() < 0.15 THEN 20 ELSE 11 + floor(random() * 5)::int END AS c FROM generate_series(1, 14) n) x;
UPDATE canais SET arquivado_em = now() WHERE random() < 0.1 AND id > 100;
UPDATE categorias SET arquivada_em = now() WHERE random() < 0.1 AND id > 10;
INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, canal_id)
  SELECT 's' || lpad(n::text, 7, '0'), 'r', 't', 'c' || n, um_grupo(n), 1, 1,
         CASE WHEN random() < 0.8 THEN 100 + 1 + floor(random() * 14)::int END FROM generate_series(1, 14) n;
-- A regra antiga (a mesma do testes/banco.sh), mais o espaço IA só para administrador.
CREATE TABLE antes AS
SELECT u.id AS usuario, 'canal' AS tipo, c.id::text AS alvo
FROM usuarios u JOIN canais c ON true JOIN categorias g ON g.id = c.categoria_id
WHERE u.guid_ad IS NOT NULL AND (g.espaco = 'humano' OR u.administrador)
  AND (g.grupo_leitura IS NULL OR EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(g.grupo_leitura)))
  AND (c.grupo_leitura IS NULL OR EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(c.grupo_leitura)));
INSERT INTO antes
SELECT u.id, 'segredo', s.id FROM usuarios u JOIN segredos s ON true
WHERE u.guid_ad IS NOT NULL
  AND EXISTS (SELECT FROM ad_de a WHERE a.login = u.login AND a.grupo = lower(s.grupo_leitura))
  AND (s.canal_id IS NULL OR EXISTS (SELECT FROM antes x WHERE x.usuario = u.id AND x.tipo = 'canal' AND x.alvo = s.canal_id::text));
GRANT SELECT ON antes, ad_de TO lastro_app;
SQL
  } | p lastro_dono r > /dev/null
  p lastro_dono r --single-transaction -f /migrations/0006_permissoes.sql > /dev/null
  depois="SELECT u.id AS usuario, 'canal' AS tipo, n.canal_id::text AS alvo FROM usuarios u, niveis_de_canal(u.id) n
    JOIN canais c ON c.id = n.canal_id WHERE u.tipo = 'pessoa' AND n.nivel > 0 AND c.id > 100
    UNION ALL SELECT u.id, 'segredo', s FROM usuarios u, segredos_de(u.id) s WHERE u.tipo = 'pessoa'"
  # O espaço IA some de todos até alguém receber espaco_ia: perda esperada, fora da conta de perdas.
  diferenca="SELECT (SELECT count(*) FROM (($depois) EXCEPT SELECT * FROM antes) g),
    (SELECT count(*) FROM (SELECT * FROM antes WHERE NOT EXISTS (SELECT FROM canais c JOIN categorias k ON k.id = c.categoria_id
        WHERE k.espaco = 'ia' AND (antes.tipo = 'canal' AND c.id::text = antes.alvo
          OR antes.tipo = 'segredo' AND c.id = (SELECT canal_id FROM segredos WHERE id = antes.alvo)))
      AND (antes.tipo = 'segredo' OR antes.alvo::bigint > 100) EXCEPT ($depois)) p)"
  p lastro_dono r -c "UPDATE usuarios u SET conferido_em = now(),
    grupos_ad = ARRAY(SELECT md5(grupo)::uuid FROM ad_de a WHERE a.login = u.login) WHERE tipo = 'pessoa'" > /dev/null
  pendente=$(p lastro_app r -c "$diferenca")
  [[ ${pendente%|*} == 0 ]] || { echo "FALHOU rodada $r: pendente ganha $pendente"; exit 1; }
  p lastro_dono r -c "UPDATE equipe_ad SET guid = md5(lower(nome))::uuid" > /dev/null
  final=$(p lastro_app r -c "$diferenca")
  extra=$(p lastro_app r -c "SELECT (SELECT count(*) FROM usuarios u, niveis_de_canal(u.id) n WHERE u.tipo = 'pessoa' AND n.nivel = 3)
    + (SELECT count(*) FROM usuarios u WHERE u.tipo = 'pessoa' AND cardinality(poderes_de(u.id)) > 0)")
  [[ $final == '0|0' && $extra == 0 ]] || { echo "FALHOU rodada $r: ganha|perde=$final gerenciar+poderes=$extra"; exit 1; }
  total=$((total + $(p lastro_app r -c "SELECT count(*) FROM antes")))
done
echo "$rodadas rodadas: ninguém ganhou; confirmado, ninguém perdeu no Humano ($total acessos comparados)."
