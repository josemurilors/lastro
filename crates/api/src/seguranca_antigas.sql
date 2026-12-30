-- Regra do P1 (lastro-ataque, 0006), por pessoa, renomeada para comparar com as consultas por conjunto.
CREATE FUNCTION antigo_equipes_de(p_usuario bigint) RETURNS SETOF bigint
LANGUAGE sql STABLE AS $$
  SELECT m.equipe_id FROM equipe_membros m WHERE m.usuario_id = p_usuario
  UNION
  SELECT a.equipe_id FROM equipe_ad a JOIN usuarios u ON u.id = p_usuario
  WHERE a.guid = ANY (u.grupos_ad) AND ad_fresco(u)
$$;

CREATE FUNCTION antigo_administrador(p_usuario bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT EXISTS (
    SELECT FROM usuarios u
    WHERE u.id = p_usuario AND u.ativo AND (u.emergencia OR (ad_fresco(u) AND EXISTS (
      SELECT FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id
      WHERE p.admin AND (t.usuario_id = u.id OR t.equipe_id IN (SELECT antigo_equipes_de(u.id)))))))
$$;

CREATE FUNCTION antigo_poderes_de(p_usuario bigint) RETURNS text[]
LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN u.emergencia THEN ARRAY['pessoas', 'canais', 'espaco_ia', 'auditoria', 'agentes']
    WHEN u.ativo AND ad_fresco(u) THEN ARRAY(
      SELECT DISTINCT x FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id, unnest(p.poderes) x
      WHERE t.usuario_id = u.id OR t.equipe_id IN (SELECT antigo_equipes_de(u.id)))
    ELSE '{}' END
  FROM usuarios u WHERE u.id = p_usuario
$$;

-- Nível em cada grupo de canais. A emergência vê tudo; o espaço IA é de quem tem `espaco_ia`.
CREATE FUNCTION antigo_niveis_de_grupo(p_usuario bigint) RETURNS TABLE (categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH eu AS (
    SELECT u.emergencia, u.ativo, 'espaco_ia' = ANY (antigo_poderes_de(u.id)) AS ia,
           ARRAY(SELECT antigo_equipes_de(u.id)) AS equipes
    FROM usuarios u WHERE u.id = p_usuario)
  SELECT g.id, (CASE
      WHEN eu.emergencia THEN 3
      WHEN NOT eu.ativo THEN 0
      WHEN g.espaco = 'ia' THEN CASE WHEN eu.ia THEN 3 ELSE 0 END
      ELSE coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.categoria_id = g.id
             AND (a.todos OR a.usuario_id = p_usuario OR a.equipe_id = ANY (eu.equipes))), 0)
    END)::smallint
  FROM categorias g, eu
$$;

CREATE FUNCTION antigo_niveis_de_canal(p_usuario bigint)
RETURNS TABLE (canal_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH eu AS (
    SELECT u.emergencia, ARRAY(SELECT antigo_equipes_de(u.id)) AS equipes FROM usuarios u WHERE u.id = p_usuario)
  SELECT c.id, c.categoria_id, (CASE
      WHEN eu.emergencia OR NOT c.lista_propria THEN g.nivel
      ELSE least(g.nivel, coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.canal_id = c.id
             AND (a.todos OR a.usuario_id = p_usuario OR a.equipe_id = ANY (eu.equipes))), 0))
    END)::smallint
  FROM canais c JOIN antigo_niveis_de_grupo(p_usuario) g ON g.categoria_id = c.categoria_id, eu
$$;

-- Segredos que a pessoa alcança: está na lista (ou é a emergência) E vê o canal onde nasceu.
-- Revelar de pessoa do AD fica suspenso sem conferência em dia.
CREATE FUNCTION antigo_segredos_de(p_usuario bigint) RETURNS SETOF text
LANGUAGE sql STABLE AS $$
  SELECT s.id FROM segredos s JOIN usuarios u ON u.id = p_usuario
  WHERE u.ativo
    AND (u.emergencia OR (ad_fresco(u) AND EXISTS (
          SELECT FROM reveladores r WHERE r.segredo_id = s.id
            AND (r.usuario_id = u.id OR r.equipe_id IN (SELECT antigo_equipes_de(u.id))))))
    AND (s.canal_id IS NULL OR s.canal_id IN (
          SELECT c.canal_id FROM antigo_niveis_de_canal(p_usuario) c WHERE c.nivel > 0))
$$;

