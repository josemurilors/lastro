-- 14 pessoas, 6 equipes, 4 grupos do AD, 5 grupos de canais, 12 canais, 12 segredos, ao acaso.
INSERT INTO usuarios (id, guid_ad, login, nome, tipo, ativo, desativado_em, emergencia, grupos_ad, conferido_em)
OVERRIDING SYSTEM VALUE
SELECT 1000 + n, CASE WHEN pessoa THEN gen_random_uuid() END, 'r' || n, 'r' || n,
       CASE WHEN pessoa THEN 'pessoa' ELSE 'local' END, ativo, CASE WHEN NOT ativo THEN now() END,
       n = 1 AND NOT pessoa,
       ARRAY(SELECT md5('g' || k)::uuid FROM generate_series(1, 4) k WHERE random() < 0.3 AND n > 0),
       CASE floor(random() * 3 + n * 0)::int WHEN 0 THEN now() WHEN 1 THEN now() - interval '2 hours' END
FROM (SELECT n, n > 1 AND random() < 0.5 AS pessoa, random() < 0.85 AS ativo FROM generate_series(1, 14) n) x;
INSERT INTO equipes (id, nome) OVERRIDING SYSTEM VALUE SELECT 2000 + n, 'r' || n FROM generate_series(1, 6) n;
INSERT INTO equipe_membros SELECT 2000 + e, 1000 + u FROM generate_series(1, 6) e, generate_series(1, 14) u WHERE random() < 0.15;
INSERT INTO equipe_ad (equipe_id, nome, guid)
SELECT 2000 + e, 'g' || k, CASE WHEN random() < 0.8 THEN md5('g' || k)::uuid END
FROM generate_series(1, 6) e, generate_series(1, 4) k WHERE random() < 0.15;
INSERT INTO papeis (id, nome, poderes) OVERRIDING SYSTEM VALUE
SELECT 3000 + n, 'r' || n, ARRAY(SELECT x FROM unnest(ARRAY['pessoas','canais','espaco_ia','auditoria','agentes']) x
  WHERE random() < 0.3 AND n > 0) FROM generate_series(1, 4) n;
INSERT INTO atribuicoes (papel_id, usuario_id) SELECT p.id, u.id FROM papeis p, usuarios u WHERE u.id > 1000 AND random() < 0.05;
INSERT INTO atribuicoes (papel_id, equipe_id) SELECT p.id, e.id FROM papeis p, equipes e WHERE e.id > 2000 AND random() < 0.07;
INSERT INTO categorias (id, nome, espaco) OVERRIDING SYSTEM VALUE
SELECT 4000 + n, 'r' || n, CASE WHEN random() < 0.25 THEN 'ia' ELSE 'humano' END FROM generate_series(1, 5) n;
INSERT INTO canais (id, categoria_id, nome, lista_propria) OVERRIDING SYSTEM VALUE
SELECT 5000 + n, 4000 + 1 + floor(random() * 5)::int, 'r' || n, random() < 0.5 FROM generate_series(1, 12) n;
INSERT INTO acessos (categoria_id, usuario_id, nivel) SELECT c.id, u.id, 1 + floor(random() * 3) FROM categorias c, usuarios u WHERE c.id > 4000 AND u.id > 1000 AND random() < 0.15;
INSERT INTO acessos (categoria_id, equipe_id, nivel) SELECT c.id, e.id, 1 + floor(random() * 3) FROM categorias c, equipes e WHERE c.id > 4000 AND e.id > 2000 AND random() < 0.2;
INSERT INTO acessos (categoria_id, todos, nivel) SELECT c.id, true, 1 + floor(random() * 3) FROM categorias c WHERE c.id > 4000 AND random() < 0.3;
INSERT INTO acessos (canal_id, usuario_id, nivel) SELECT c.id, u.id, 1 + floor(random() * 3) FROM canais c, usuarios u WHERE c.id > 5000 AND u.id > 1000 AND random() < 0.12;
INSERT INTO acessos (canal_id, equipe_id, nivel) SELECT c.id, e.id, 1 + floor(random() * 3) FROM canais c, equipes e WHERE c.id > 5000 AND e.id > 2000 AND random() < 0.15;
INSERT INTO acessos (canal_id, todos, nivel) SELECT c.id, true, 1 + floor(random() * 3) FROM canais c WHERE c.id > 5000 AND random() < 0.2;
INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, criado_por, alterado_por, responsavel_id, canal_id)
SELECT 's' || lpad(n::text, 7, '0'), 'r', 't', 'r' || n, 'r', 1001, 1001, 1001,
       CASE WHEN random() < 0.8 THEN 5000 + 1 + floor(random() * 12)::int END FROM generate_series(1, 12) n;
INSERT INTO reveladores (segredo_id, usuario_id) SELECT s.id, u.id FROM segredos s, usuarios u WHERE u.id > 1000 AND random() < 0.1;
INSERT INTO reveladores (segredo_id, equipe_id) SELECT s.id, e.id FROM segredos s, equipes e WHERE e.id > 2000 AND random() < 0.15;
