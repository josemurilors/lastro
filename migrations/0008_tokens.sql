-- Tokens, identidade das IAs e as duas chaves (docs/identidade.md, entrega 2; docs/espacos.md).

CREATE EXTENSION pg_trgm;

-- A IA é uma conta própria, sem senha e sem AD: autoria e auditoria saem com o nome dela.
ALTER TABLE usuarios DROP CONSTRAINT usuarios_tipo_check, DROP CONSTRAINT usuarios_check;
ALTER TABLE usuarios ADD CONSTRAINT usuarios_tipo_check CHECK (tipo IN ('pessoa', 'local', 'ia'));
ALTER TABLE usuarios ADD CONSTRAINT usuarios_guid CHECK ((tipo = 'pessoa') = (guid_ad IS NOT NULL));
ALTER TABLE usuarios ADD COLUMN ia boolean GENERATED ALWAYS AS (tipo = 'ia') STORED;

CREATE TABLE agentes (
  usuario_id      bigint PRIMARY KEY REFERENCES usuarios ON DELETE RESTRICT,
  limite_grupos   int NOT NULL DEFAULT 20 CHECK (limite_grupos >= 0),
  limite_canais   int NOT NULL DEFAULT 200 CHECK (limite_canais >= 0),
  limite_escritas int NOT NULL DEFAULT 60 CHECK (limite_escritas >= 0)
);

-- Só o hash do token é guardado.
CREATE TABLE tokens (
  id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  usuario_id  bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  criado_por  bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  nome        text NOT NULL CHECK (btrim(nome) <> ''),
  hash        text NOT NULL UNIQUE,
  escopos     text[] NOT NULL DEFAULT '{}'
              CHECK (escopos <@ ARRAY['humanos:ler', 'humanos:escrever', 'ia:ler', 'ia:escrever']),
  criado_em   timestamptz NOT NULL DEFAULT now(),
  expira_em   timestamptz NOT NULL CHECK (expira_em <= criado_em + interval '366 days'),
  usado_em    timestamptz,
  revogado_em timestamptz
);

CREATE TABLE ia_chaves (
  unica      boolean PRIMARY KEY DEFAULT true CHECK (unica),
  le_humanos boolean NOT NULL DEFAULT false,
  escreve    boolean NOT NULL DEFAULT true
);
INSERT INTO ia_chaves DEFAULT VALUES;
-- Canais restritos marcados um a um em "Escolher canais".
CREATE TABLE ia_canais (canal_id bigint PRIMARY KEY REFERENCES canais);

GRANT SELECT, INSERT, UPDATE ON agentes, tokens TO lastro_app;
GRANT SELECT, UPDATE ON ia_chaves TO lastro_app;
GRANT SELECT, INSERT, DELETE ON ia_canais TO lastro_app;

-- O que a IA lê no espaço Humanos: nada com a chave desligada; ligada, os canais abertos a todos
-- e os marcados.
CREATE FUNCTION canais_da_ia_no_humano() RETURNS TABLE (canal_id bigint, categoria_id bigint)
LANGUAGE sql STABLE AS $$
  SELECT c.id, c.categoria_id FROM ia_chaves k, canais c JOIN categorias g ON g.id = c.categoria_id
  WHERE k.le_humanos AND g.espaco = 'humano' AND (
    EXISTS (SELECT FROM ia_canais m WHERE m.canal_id = c.id)
    OR EXISTS (SELECT FROM acessos a WHERE a.categoria_id = g.id AND a.todos)
       AND (NOT c.lista_propria OR EXISTS (SELECT FROM acessos a WHERE a.canal_id = c.id AND a.todos)))
$$;

CREATE OR REPLACE FUNCTION equipes_dos(p_usuarios bigint[]) RETURNS TABLE (usuario_id bigint, equipe_id bigint)
LANGUAGE sql STABLE AS $$
  SELECT m.usuario_id, m.equipe_id FROM equipe_membros m JOIN usuarios u ON u.id = m.usuario_id
  WHERE m.usuario_id = ANY (p_usuarios) AND NOT u.ia
  UNION
  SELECT u.id, a.equipe_id FROM usuarios u JOIN equipe_ad a ON a.guid = ANY (u.grupos_ad)
  WHERE u.id = ANY (p_usuarios) AND ad_fresco(u)
$$;

CREATE OR REPLACE FUNCTION administrador(p_usuario bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT EXISTS (
    SELECT FROM usuarios u
    WHERE u.id = p_usuario AND u.ativo AND NOT u.ia AND (u.emergencia OR (ad_fresco(u) AND EXISTS (
      SELECT FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id
      WHERE p.admin AND (t.usuario_id = u.id OR t.equipe_id IN (SELECT equipes_de(u.id)))))))
$$;

-- A IA só tem o poder de organizar o próprio espaço, e só com a escrita ligada.
CREATE OR REPLACE FUNCTION poderes_de(p_usuario bigint) RETURNS text[]
LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN u.emergencia THEN ARRAY['pessoas', 'canais', 'espaco_ia', 'auditoria', 'agentes']
    WHEN u.ia THEN CASE WHEN u.ativo AND (SELECT escreve FROM ia_chaves) THEN ARRAY['espaco_ia'] ELSE '{}' END
    WHEN u.ativo AND ad_fresco(u) THEN ARRAY(
      SELECT DISTINCT x FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id, unnest(p.poderes) x
      WHERE t.usuario_id = u.id OR t.equipe_id IN (SELECT equipes_de(u.id)))
    ELSE '{}' END
  FROM usuarios u WHERE u.id = p_usuario
$$;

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
      ELSE coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.categoria_id = g.id
             AND (a.todos OR a.usuario_id = eu.id OR a.equipe_id = ANY (eu.equipes))), 0)
    END)::smallint
  FROM categorias g, eu
$$;

CREATE OR REPLACE FUNCTION canais_dos(p_usuarios bigint[])
RETURNS TABLE (usuario_id bigint, canal_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH t AS MATERIALIZED (
    SELECT q.usuario_id, array_agg(q.equipe_id) AS equipes FROM equipes_dos(p_usuarios) q GROUP BY 1),
  eu AS MATERIALIZED (
    SELECT u.id, u.emergencia, u.ia AS agente, coalesce(t.equipes, '{}') AS equipes
    FROM usuarios u LEFT JOIN t ON t.usuario_id = u.id WHERE u.id = ANY (p_usuarios)),
  liberados AS MATERIALIZED (SELECT h.canal_id FROM canais_da_ia_no_humano() h)
  SELECT eu.id, c.id, c.categoria_id, (CASE
      WHEN eu.agente AND cat.espaco = 'humano'
        THEN CASE WHEN c.id IN (SELECT l.canal_id FROM liberados l) THEN least(g.nivel, 1) ELSE 0 END
      WHEN eu.emergencia OR eu.agente OR NOT c.lista_propria THEN g.nivel
      ELSE least(g.nivel, coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.canal_id = c.id
             AND (a.todos OR a.usuario_id = eu.id OR a.equipe_id = ANY (eu.equipes))), 0))
    END)::smallint
  FROM grupos_dos(p_usuarios) g
  JOIN canais c ON c.categoria_id = g.categoria_id
  JOIN categorias cat ON cat.id = c.categoria_id
  JOIN eu ON eu.id = g.usuario_id
$$;

CREATE OR REPLACE FUNCTION segredos_dos(p_usuarios bigint[]) RETURNS TABLE (usuario_id bigint, segredo_id text)
LANGUAGE sql STABLE AS $$
  WITH vivos AS MATERIALIZED (
    SELECT u.id, u.emergencia, ad_fresco(u) AS fresco FROM usuarios u
    WHERE u.id = ANY (p_usuarios) AND u.ativo AND NOT u.ia),
  lista AS (
    SELECT r.segredo_id, r.usuario_id FROM reveladores r
    UNION
    SELECT r.segredo_id, q.usuario_id FROM reveladores r
    JOIN equipes_dos(p_usuarios) q ON q.equipe_id = r.equipe_id),
  alcance AS (
    SELECT v.id, l.segredo_id FROM lista l JOIN vivos v ON v.id = l.usuario_id
    WHERE v.fresco AND NOT v.emergencia
    UNION ALL
    SELECT v.id, s.id FROM vivos v, segredos s WHERE v.emergencia),
  visiveis AS (SELECT c.usuario_id, c.canal_id FROM canais_dos(p_usuarios) c WHERE c.nivel > 0)
  SELECT a.id, s.id FROM alcance a
  JOIN segredos s ON s.id = a.segredo_id
  LEFT JOIN visiveis c ON c.usuario_id = a.id AND c.canal_id = s.canal_id
  WHERE s.canal_id IS NULL OR c.canal_id IS NOT NULL
$$;

-- Senha refeita ou trocada e conta desativada revogam os tokens da pessoa, venha de onde vier.
-- Pausar uma IA não revoga.
CREATE FUNCTION revogar_tokens() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE quem bigint;
BEGIN
  IF TG_TABLE_NAME = 'usuarios' THEN
    quem := NEW.id;
  ELSIF TG_TABLE_NAME = 'senhas_contas' THEN
    quem := NEW.usuario_id;
  ELSE
    SELECT id INTO quem FROM usuarios WHERE emergencia;
  END IF;
  UPDATE tokens SET revogado_em = now() WHERE usuario_id = quem AND revogado_em IS NULL;
  RETURN NULL;
END $$;
CREATE TRIGGER usuarios_revogar_tokens AFTER UPDATE OF ativo ON usuarios
  FOR EACH ROW WHEN (NOT NEW.ativo AND NEW.tipo <> 'ia') EXECUTE FUNCTION revogar_tokens();
CREATE TRIGGER senhas_revogar_tokens AFTER UPDATE OF hash ON senhas_contas
  FOR EACH ROW EXECUTE FUNCTION revogar_tokens();
CREATE TRIGGER senha_local_revogar_tokens AFTER INSERT OR UPDATE ON senha_local
  FOR EACH ROW EXECUTE FUNCTION revogar_tokens();
