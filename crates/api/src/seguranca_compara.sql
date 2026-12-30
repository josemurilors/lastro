WITH p AS MATERIALIZED (SELECT array_agg(id) AS ids FROM usuarios),
-- um subconjunto, para pegar mistura entre pessoas na consulta em lote
s AS MATERIALIZED (SELECT array_agg(id) AS ids FROM usuarios WHERE id % 3 = 0),
velho AS MATERIALIZED (
  SELECT 'canal' AS t, u.id AS u, x.canal_id::text AS a, x.nivel::text AS n FROM usuarios u, antigo_niveis_de_canal(u.id) x
  UNION ALL SELECT 'grupo', u.id, x.categoria_id::text, x.nivel::text FROM usuarios u, antigo_niveis_de_grupo(u.id) x
  UNION ALL SELECT 'segredo', u.id, x, '' FROM usuarios u, antigo_segredos_de(u.id) x
  UNION ALL SELECT 'equipe', u.id, x::text, '' FROM usuarios u, antigo_equipes_de(u.id) x
  UNION ALL SELECT 'poder', u.id, coalesce((SELECT string_agg(y, ',' ORDER BY y) FROM unnest(antigo_poderes_de(u.id)) y), ''), antigo_administrador(u.id)::text FROM usuarios u),
novo AS MATERIALIZED (
  SELECT 'canal' AS t, x.usuario_id AS u, x.canal_id::text AS a, x.nivel::text AS n FROM p, canais_dos(p.ids) x
  UNION ALL SELECT 'grupo', x.usuario_id, x.categoria_id::text, x.nivel::text FROM p, grupos_dos(p.ids) x
  UNION ALL SELECT 'segredo', x.usuario_id, x.segredo_id, '' FROM p, segredos_dos(p.ids) x
  UNION ALL SELECT 'equipe', x.usuario_id, x.equipe_id::text, '' FROM p, equipes_dos(p.ids) x
  UNION ALL SELECT 'poder', u.id, coalesce((SELECT string_agg(y, ',' ORDER BY y) FROM unnest(poderes_de(u.id)) y), ''), administrador(u.id)::text FROM usuarios u),
um AS MATERIALIZED (
  SELECT 'canal' AS t, u.id AS u, x.canal_id::text AS a, x.nivel::text AS n FROM usuarios u, niveis_de_canal(u.id) x
  UNION ALL SELECT 'grupo', u.id, x.categoria_id::text, x.nivel::text FROM usuarios u, niveis_de_grupo(u.id) x
  UNION ALL SELECT 'segredo', u.id, x, '' FROM usuarios u, segredos_de(u.id) x
  UNION ALL SELECT 'equipe', u.id, x::text, '' FROM usuarios u, equipes_de(u.id) x),
parte AS MATERIALIZED (
  SELECT 'canal' AS t, x.usuario_id AS u, x.canal_id::text AS a, x.nivel::text AS n FROM s, canais_dos(s.ids) x
  UNION ALL SELECT 'segredo', x.usuario_id, x.segredo_id, '' FROM s, segredos_dos(s.ids) x),
dif AS (
  SELECT 'lote a mais' AS d, * FROM (SELECT * FROM novo EXCEPT ALL SELECT * FROM velho) a
  UNION ALL SELECT 'lote a menos', * FROM (SELECT * FROM velho EXCEPT ALL SELECT * FROM novo) b
  UNION ALL SELECT 'um a mais', * FROM (SELECT * FROM um EXCEPT ALL SELECT * FROM velho) c
  UNION ALL SELECT 'um a menos', * FROM (SELECT * FROM velho WHERE t <> 'poder' EXCEPT ALL SELECT * FROM um) d
  UNION ALL SELECT 'parte', * FROM (
    (SELECT * FROM parte EXCEPT ALL SELECT velho.* FROM velho, s WHERE velho.u = ANY (s.ids) AND velho.t IN ('canal','segredo'))
    UNION ALL (SELECT velho.* FROM velho, s WHERE velho.u = ANY (s.ids) AND velho.t IN ('canal','segredo') EXCEPT ALL SELECT * FROM parte)) e)
SELECT ARRAY(SELECT concat_ws(' ', d, t, u, a, n) FROM dif LIMIT 10),
       (SELECT count(*) FROM velho WHERE t = 'canal' AND n <> '0'),
       (SELECT count(*) FROM velho WHERE t = 'segredo'),
       (SELECT count(*) FROM velho WHERE t = 'grupo' AND n <> '0'),
       (SELECT count(*) FROM velho WHERE t = 'poder' AND a <> '')
