-- Subgrupos (um nível) e apagar grupo, que é lógico (docs/canais.md, docs/permissoes.md).

ALTER TABLE categorias
  ADD COLUMN pai_id bigint REFERENCES categorias,
  ADD COLUMN apagada_em timestamptz,
  ADD COLUMN apagada_por bigint REFERENCES usuarios ON DELETE RESTRICT;
-- O nome de um grupo apagado fica livre.
DROP INDEX categorias_nome;
CREATE UNIQUE INDEX categorias_nome ON categorias (espaco, lower(nome)) WHERE apagada_em IS NULL;
GRANT INSERT (pai_id), UPDATE (apagada_em, apagada_por) ON categorias TO lastro_app;

CREATE FUNCTION subgrupo_valido() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF TG_OP = 'UPDATE' THEN
    IF NEW.pai_id IS DISTINCT FROM OLD.pai_id THEN
      RAISE EXCEPTION 'o grupo de cima não muda' USING ERRCODE = 'check_violation';
    END IF;
  ELSIF NEW.pai_id IS NOT NULL AND NOT EXISTS (
    SELECT FROM categorias p WHERE p.id = NEW.pai_id AND p.pai_id IS NULL AND p.espaco = NEW.espaco
      AND p.arquivada_em IS NULL AND p.apagada_em IS NULL) THEN
    RAISE EXCEPTION 'subgrupo só dentro de um grupo ativo, do mesmo espaço e que não seja subgrupo'
      USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER categorias_subgrupo BEFORE INSERT OR UPDATE ON categorias
  FOR EACH ROW EXECUTE FUNCTION subgrupo_valido();

CREATE FUNCTION acesso_so_no_grupo_de_cima() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF EXISTS (SELECT FROM categorias g WHERE g.id = NEW.categoria_id AND g.pai_id IS NOT NULL) THEN
    RAISE EXCEPTION 'subgrupo não tem lista de acesso' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER acessos_subgrupo BEFORE INSERT OR UPDATE ON acessos
  FOR EACH ROW EXECUTE FUNCTION acesso_so_no_grupo_de_cima();

-- Para o que não passa por `grupos_dos`.
CREATE FUNCTION canal_apagado(p_canal bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT EXISTS (SELECT FROM canais c JOIN categorias g ON g.id = c.categoria_id
                 WHERE c.id = p_canal AND g.apagada_em IS NOT NULL)
$$;

-- Só para a auditoria: quem veria o grupo apagado, pela lista que ele tinha.
CREATE FUNCTION veria_o_apagado(p_usuario bigint, p_grupo bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN g.espaco = 'ia' THEN 'espaco_ia' = ANY (poderes_de(p_usuario))
    ELSE EXISTS (SELECT FROM acessos a WHERE a.categoria_id = coalesce(g.pai_id, g.id)
           AND (a.todos OR a.usuario_id = p_usuario
                OR a.equipe_id IN (SELECT equipes_de(p_usuario)))) END
  FROM categorias g WHERE g.id = p_grupo
$$;

-- Daqui para baixo: as funções da 0006 e da 0008 com o acesso do grupo de cima e sem os apagados.
CREATE OR REPLACE FUNCTION grupos_dos(p_usuarios bigint[])
RETURNS TABLE (usuario_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH t AS MATERIALIZED (
    SELECT q.usuario_id, array_agg(q.equipe_id) AS equipes FROM equipes_dos(p_usuarios) q GROUP BY 1),
  eu AS MATERIALIZED (
    SELECT u.id, u.emergencia, u.ativo, u.ia AS agente, 'espaco_ia' = ANY (poderes_de(u.id)) AS ia,
           coalesce(t.equipes, '{}') AS equipes
    FROM usuarios u LEFT JOIN t ON t.usuario_id = u.id WHERE u.id = ANY (p_usuarios)),
  liberados AS MATERIALIZED (SELECT DISTINCT h.categoria_id FROM canais_da_ia_no_humano() h)
  SELECT eu.id, g.id, (CASE
      WHEN eu.emergencia THEN 3
      WHEN NOT eu.ativo THEN 0
      WHEN eu.agente THEN CASE
        WHEN g.espaco = 'ia' THEN (SELECT CASE WHEN escreve THEN 3 ELSE 1 END FROM ia_chaves)
        WHEN g.id IN (SELECT l.categoria_id FROM liberados l) THEN 1
        ELSE 0 END
      WHEN g.espaco = 'ia' THEN CASE WHEN eu.ia THEN 3 ELSE 0 END
      ELSE coalesce((SELECT max(a.nivel) FROM acessos a
             WHERE a.categoria_id = coalesce(g.pai_id, g.id)
             AND (a.todos OR a.usuario_id = eu.id OR a.equipe_id = ANY (eu.equipes))), 0)
    END)::smallint
  FROM categorias g, eu
  WHERE g.apagada_em IS NULL
$$;

CREATE OR REPLACE FUNCTION canais_da_ia_no_humano() RETURNS TABLE (canal_id bigint, categoria_id bigint)
LANGUAGE sql STABLE AS $$
  SELECT c.id, c.categoria_id FROM ia_chaves k, canais c JOIN categorias g ON g.id = c.categoria_id
  WHERE k.le_humanos AND g.espaco = 'humano' AND g.apagada_em IS NULL AND (
    EXISTS (SELECT FROM ia_canais m WHERE m.canal_id = c.id)
    OR EXISTS (SELECT FROM acessos a WHERE a.categoria_id = coalesce(g.pai_id, g.id) AND a.todos)
       AND (NOT c.lista_propria OR EXISTS (SELECT FROM acessos a WHERE a.canal_id = c.id AND a.todos)))
$$;

CREATE OR REPLACE FUNCTION quem_ve(p_categoria bigint, p_canal bigint) RETURNS text
LANGUAGE sql STABLE AS $$
  WITH alvo AS (
    SELECT coalesce((SELECT pai_id FROM categorias WHERE id = p_categoria), p_categoria) AS grupo)
  SELECT CASE
    WHEN p_canal IS NOT NULL AND NOT (SELECT lista_propria FROM canais WHERE id = p_canal) THEN NULL
    WHEN p_categoria IS NOT NULL AND (SELECT espaco FROM categorias WHERE id = p_categoria) = 'ia' THEN NULL
    WHEN EXISTS (SELECT FROM acessos WHERE (categoria_id = alvo.grupo OR canal_id = p_canal) AND todos) THEN NULL
    ELSE coalesce((SELECT string_agg(coalesce(e.nome, u.nome), ' ou ' ORDER BY lower(coalesce(e.nome, u.nome)))
           FROM acessos a LEFT JOIN equipes e ON e.id = a.equipe_id LEFT JOIN usuarios u ON u.id = a.usuario_id
           WHERE (a.categoria_id = alvo.grupo OR a.canal_id = p_canal) AND a.nivel < 3),
         'só quem gerencia')
  END
  FROM alvo
$$;
