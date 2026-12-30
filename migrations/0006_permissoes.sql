-- Permissões (docs/permissoes.md, entrega 1).

-- As funções de permissão têm custo estimado alto e o JIT gastava centenas de ms compilando
-- consultas de frações de ms.
DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET jit = off', current_database()); END $$;

-- Várias contas locais; a de infra/conta-local.sh é a emergência, marcada às claras.
ALTER TABLE usuarios ADD COLUMN emergencia boolean NOT NULL DEFAULT false;
UPDATE usuarios SET emergencia = true WHERE tipo = 'local';
ALTER TABLE usuarios ADD CONSTRAINT usuarios_emergencia_local CHECK (NOT emergencia OR tipo = 'local');
DROP INDEX usuarios_conta_local;
CREATE UNIQUE INDEX usuarios_emergencia ON usuarios (emergencia) WHERE emergencia;
-- Login único entre locais; uma pessoa do AD pode ter o mesmo.
DROP INDEX usuarios_login_ativo;
CREATE UNIQUE INDEX usuarios_login_local ON usuarios (lower(login)) WHERE tipo = 'local' AND NOT emergencia;
CREATE UNIQUE INDEX usuarios_login_ad ON usuarios (lower(login)) WHERE ativo AND tipo = 'pessoa';

-- Senha das contas locais comuns. A da emergência continua no arquivo (e em senha_local).
CREATE TABLE senhas_contas (
  usuario_id bigint PRIMARY KEY REFERENCES usuarios ON DELETE RESTRICT,
  hash       text NOT NULL CHECK (hash LIKE '$argon2id$%'),
  -- Preenchido: senha inicial, só serve para escolher outra, e vence aqui.
  vence_em   timestamptz,
  -- Quem refez a senha: a pessoa vê ao entrar, até escolher outra.
  refeita_por bigint REFERENCES usuarios ON DELETE RESTRICT,
  trocada_em timestamptz NOT NULL DEFAULT now()
);
GRANT SELECT, INSERT, UPDATE ON senhas_contas TO lastro_app;
GRANT INSERT (emergencia), UPDATE (emergencia) ON usuarios TO lastro_app;

-- O que o AD disse na última conferência que deu certo. Vale 60 minutos.
ALTER TABLE usuarios ADD COLUMN grupos_ad uuid[] NOT NULL DEFAULT '{}';
ALTER TABLE usuarios ADD COLUMN conferido_em timestamptz;
GRANT INSERT (grupos_ad, conferido_em), UPDATE (grupos_ad, conferido_em) ON usuarios TO lastro_app;

CREATE TABLE equipes (
  id        bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nome      text NOT NULL CHECK (btrim(nome) <> ''),
  criado_em timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX equipes_nome ON equipes (lower(nome));
CREATE TABLE equipe_membros (
  equipe_id  bigint NOT NULL REFERENCES equipes,
  usuario_id bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  PRIMARY KEY (equipe_id, usuario_id)
);
CREATE TABLE equipe_responsaveis (
  equipe_id  bigint NOT NULL REFERENCES equipes,
  usuario_id bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  PRIMARY KEY (equipe_id, usuario_id)
);
-- guid nulo: pendente, não dá acesso a ninguém até um Administrador confirmar qual é o grupo.
CREATE TABLE equipe_ad (
  equipe_id bigint NOT NULL REFERENCES equipes,
  nome      text NOT NULL CHECK (btrim(nome) <> ''),
  guid      uuid,
  local     text,
  PRIMARY KEY (equipe_id, nome)
);

CREATE TABLE papeis (
  id      bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nome    text NOT NULL CHECK (btrim(nome) <> ''),
  poderes text[] NOT NULL DEFAULT '{}'
          CHECK (poderes <@ ARRAY['pessoas', 'canais', 'espaco_ia', 'auditoria', 'agentes']),
  fixo    boolean NOT NULL DEFAULT false,
  -- Só o papel Administrador.
  admin   boolean NOT NULL DEFAULT false CHECK (NOT admin OR fixo)
);
CREATE UNIQUE INDEX papeis_nome ON papeis (lower(nome));
INSERT INTO papeis (nome, poderes, fixo, admin)
  VALUES ('Administrador', ARRAY['pessoas', 'canais', 'espaco_ia', 'auditoria', 'agentes'], true, true),
         ('Membro', '{}', true, false);
CREATE TABLE atribuicoes (
  papel_id   bigint NOT NULL REFERENCES papeis,
  usuario_id bigint REFERENCES usuarios ON DELETE RESTRICT,
  equipe_id  bigint REFERENCES equipes,
  CHECK (num_nonnulls(usuario_id, equipe_id) = 1),
  UNIQUE NULLS NOT DISTINCT (papel_id, usuario_id, equipe_id)
);

-- Níveis: 1 ver, 2 escrever, 3 gerenciar. Só existe conceder.
CREATE TABLE acessos (
  categoria_id bigint REFERENCES categorias,
  canal_id     bigint REFERENCES canais,
  usuario_id   bigint REFERENCES usuarios ON DELETE RESTRICT,
  equipe_id    bigint REFERENCES equipes,
  todos        boolean NOT NULL DEFAULT false,
  nivel        smallint NOT NULL CHECK (nivel BETWEEN 1 AND 3),
  CHECK (num_nonnulls(categoria_id, canal_id) = 1),
  CHECK (num_nonnulls(usuario_id, equipe_id) + todos::int = 1),
  UNIQUE NULLS NOT DISTINCT (categoria_id, canal_id, usuario_id, equipe_id, todos)
);
-- Lista própria só restringe: vale o menor entre o grupo e o canal.
ALTER TABLE canais ADD COLUMN lista_propria boolean NOT NULL DEFAULT false;

ALTER TABLE segredos ADD COLUMN responsavel_id bigint REFERENCES usuarios ON DELETE RESTRICT;
UPDATE segredos SET responsavel_id = criado_por;
ALTER TABLE segredos ALTER COLUMN responsavel_id SET NOT NULL;
CREATE TABLE reveladores (
  segredo_id text NOT NULL REFERENCES segredos,
  usuario_id bigint REFERENCES usuarios ON DELETE RESTRICT,
  equipe_id  bigint REFERENCES equipes,
  CHECK (num_nonnulls(usuario_id, equipe_id) = 1),
  UNIQUE NULLS NOT DISTINCT (segredo_id, usuario_id, equipe_id)
);

GRANT SELECT, INSERT, UPDATE, DELETE ON equipes, equipe_membros, equipe_responsaveis, equipe_ad,
  atribuicoes, acessos, reveladores TO lastro_app;
GRANT SELECT, INSERT (nome, poderes), UPDATE (nome, poderes) ON papeis TO lastro_app;
GRANT UPDATE (lista_propria) ON canais TO lastro_app;
GRANT INSERT (responsavel_id), UPDATE (responsavel_id) ON segredos TO lastro_app;
CREATE FUNCTION papel_fixo() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  IF OLD.fixo THEN
    RAISE EXCEPTION 'papel fixo não muda' USING ERRCODE = 'DT423';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER papeis_fixos BEFORE UPDATE ON papeis FOR EACH ROW EXECUTE FUNCTION papel_fixo();

-- ---------------------------------------------------------------------------------------------
-- A decisão, num lugar só. Tudo o que a API mostra ou aceita sai destas funções.

CREATE FUNCTION ad_fresco(u usuarios) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT u.tipo = 'local' OR coalesce(u.conferido_em > now() - interval '60 minutes', false)
$$;

-- As funções *_dos calculam várias pessoas de uma vez (a prévia e as travas olham todas); as
-- *_de e niveis_* são o mesmo cálculo para uma só.

-- Equipes: à mão sempre; pelo AD só com a conferência em dia.
CREATE FUNCTION equipes_dos(p_usuarios bigint[]) RETURNS TABLE (usuario_id bigint, equipe_id bigint)
LANGUAGE sql STABLE AS $$
  SELECT m.usuario_id, m.equipe_id FROM equipe_membros m WHERE m.usuario_id = ANY (p_usuarios)
  UNION
  SELECT u.id, a.equipe_id FROM usuarios u JOIN equipe_ad a ON a.guid = ANY (u.grupos_ad)
  WHERE u.id = ANY (p_usuarios) AND ad_fresco(u)
$$;

CREATE FUNCTION equipes_de(p_usuario bigint) RETURNS SETOF bigint
LANGUAGE sql STABLE ROWS 5 AS $$
  SELECT equipe_id FROM equipes_dos(ARRAY[p_usuario])
$$;

CREATE FUNCTION administrador(p_usuario bigint) RETURNS boolean
LANGUAGE sql STABLE AS $$
  SELECT EXISTS (
    SELECT FROM usuarios u
    WHERE u.id = p_usuario AND u.ativo AND (u.emergencia OR (ad_fresco(u) AND EXISTS (
      SELECT FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id
      WHERE p.admin AND (t.usuario_id = u.id OR t.equipe_id IN (SELECT equipes_de(u.id)))))))
$$;

CREATE FUNCTION poderes_de(p_usuario bigint) RETURNS text[]
LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN u.emergencia THEN ARRAY['pessoas', 'canais', 'espaco_ia', 'auditoria', 'agentes']
    WHEN u.ativo AND ad_fresco(u) THEN ARRAY(
      SELECT DISTINCT x FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id, unnest(p.poderes) x
      WHERE t.usuario_id = u.id OR t.equipe_id IN (SELECT equipes_de(u.id)))
    ELSE '{}' END
  FROM usuarios u WHERE u.id = p_usuario
$$;

-- Nível em cada grupo de canais. A emergência vê tudo; o espaço IA é de quem tem `espaco_ia`.
CREATE FUNCTION grupos_dos(p_usuarios bigint[])
RETURNS TABLE (usuario_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH t AS MATERIALIZED (
    SELECT q.usuario_id, array_agg(q.equipe_id) AS equipes FROM equipes_dos(p_usuarios) q GROUP BY 1),
  eu AS MATERIALIZED (
    SELECT u.id, u.emergencia, u.ativo, 'espaco_ia' = ANY (poderes_de(u.id)) AS ia,
           coalesce(t.equipes, '{}') AS equipes
    FROM usuarios u LEFT JOIN t ON t.usuario_id = u.id WHERE u.id = ANY (p_usuarios))
  SELECT eu.id, g.id, (CASE
      WHEN eu.emergencia THEN 3
      WHEN NOT eu.ativo THEN 0
      WHEN g.espaco = 'ia' THEN CASE WHEN eu.ia THEN 3 ELSE 0 END
      ELSE coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.categoria_id = g.id
             AND (a.todos OR a.usuario_id = eu.id OR a.equipe_id = ANY (eu.equipes))), 0)
    END)::smallint
  FROM categorias g, eu
$$;

CREATE FUNCTION canais_dos(p_usuarios bigint[])
RETURNS TABLE (usuario_id bigint, canal_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  WITH t AS MATERIALIZED (
    SELECT q.usuario_id, array_agg(q.equipe_id) AS equipes FROM equipes_dos(p_usuarios) q GROUP BY 1),
  eu AS MATERIALIZED (
    SELECT u.id, u.emergencia, coalesce(t.equipes, '{}') AS equipes
    FROM usuarios u LEFT JOIN t ON t.usuario_id = u.id WHERE u.id = ANY (p_usuarios))
  SELECT eu.id, c.id, c.categoria_id, (CASE
      WHEN eu.emergencia OR NOT c.lista_propria THEN g.nivel
      ELSE least(g.nivel, coalesce((SELECT max(a.nivel) FROM acessos a WHERE a.canal_id = c.id
             AND (a.todos OR a.usuario_id = eu.id OR a.equipe_id = ANY (eu.equipes))), 0))
    END)::smallint
  FROM grupos_dos(p_usuarios) g
  JOIN canais c ON c.categoria_id = g.categoria_id
  JOIN eu ON eu.id = g.usuario_id
$$;

-- Segredos que a pessoa alcança: está na lista (ou é a emergência) E vê o canal onde nasceu.
-- Revelar de pessoa do AD fica suspenso sem conferência em dia.
CREATE FUNCTION segredos_dos(p_usuarios bigint[]) RETURNS TABLE (usuario_id bigint, segredo_id text)
LANGUAGE sql STABLE AS $$
  WITH vivos AS MATERIALIZED (
    SELECT u.id, u.emergencia, ad_fresco(u) AS fresco FROM usuarios u
    WHERE u.id = ANY (p_usuarios) AND u.ativo),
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

CREATE FUNCTION niveis_de_grupo(p_usuario bigint) RETURNS TABLE (categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  SELECT categoria_id, nivel FROM grupos_dos(ARRAY[p_usuario])
$$;

CREATE FUNCTION niveis_de_canal(p_usuario bigint)
RETURNS TABLE (canal_id bigint, categoria_id bigint, nivel smallint)
LANGUAGE sql STABLE AS $$
  SELECT canal_id, categoria_id, nivel FROM canais_dos(ARRAY[p_usuario])
$$;

CREATE FUNCTION segredos_de(p_usuario bigint) RETURNS SETOF text
LANGUAGE sql STABLE AS $$
  SELECT segredo_id FROM segredos_dos(ARRAY[p_usuario])
$$;

-- Para as telas e para o pacote: quem lê um grupo (ou um canal com lista própria), em uma linha.
-- Nulo: todos os que entram, ou o canal herda.
CREATE FUNCTION quem_ve(p_categoria bigint, p_canal bigint) RETURNS text
LANGUAGE sql STABLE AS $$
  SELECT CASE
    WHEN p_canal IS NOT NULL AND NOT (SELECT lista_propria FROM canais WHERE id = p_canal) THEN NULL
    WHEN p_categoria IS NOT NULL AND (SELECT espaco FROM categorias WHERE id = p_categoria) = 'ia' THEN NULL
    WHEN EXISTS (SELECT FROM acessos WHERE (categoria_id = p_categoria OR canal_id = p_canal) AND todos) THEN NULL
    ELSE coalesce((SELECT string_agg(coalesce(e.nome, u.nome), ' ou ' ORDER BY lower(coalesce(e.nome, u.nome)))
           FROM acessos a LEFT JOIN equipes e ON e.id = a.equipe_id LEFT JOIN usuarios u ON u.id = a.usuario_id
           WHERE (a.categoria_id = p_categoria OR a.canal_id = p_canal) AND a.nivel < 3),
         'só quem gerencia')
  END
$$;

-- ---------------------------------------------------------------------------------------------
-- Conversão do que já existe. Cada caso à parte; ninguém ganha acesso que não tinha.

-- Uma equipe por grupo do AD citado, com o nome dele, pendente de confirmação.
INSERT INTO equipes (nome)
  SELECT min(n) FROM (
    SELECT grupo_leitura AS n FROM categorias WHERE grupo_leitura IS NOT NULL
    UNION ALL SELECT grupo_leitura FROM canais WHERE grupo_leitura IS NOT NULL
    UNION ALL SELECT grupo_leitura FROM segredos
  ) x GROUP BY lower(n);
INSERT INTO equipe_ad (equipe_id, nome) SELECT id, nome FROM equipes;

INSERT INTO acessos (categoria_id, todos, nivel)
  SELECT id, true, 2 FROM categorias WHERE espaco = 'humano' AND grupo_leitura IS NULL;
INSERT INTO acessos (categoria_id, equipe_id, nivel)
  SELECT g.id, e.id, 2 FROM categorias g JOIN equipes e ON lower(e.nome) = lower(g.grupo_leitura)
  WHERE g.espaco = 'humano';
UPDATE canais SET lista_propria = true WHERE grupo_leitura IS NOT NULL;
INSERT INTO acessos (canal_id, equipe_id, nivel)
  SELECT c.id, e.id, 2 FROM canais c JOIN equipes e ON lower(e.nome) = lower(c.grupo_leitura);
INSERT INTO reveladores (segredo_id, equipe_id)
  SELECT s.id, e.id FROM segredos s JOIN equipes e ON lower(e.nome) = lower(s.grupo_leitura);

-- O "quem vê" antigo passa a valer só pelas listas acima.
ALTER TABLE categorias DROP CONSTRAINT categorias_ia_sem_quem_ve;
DROP TRIGGER canais_espaco ON canais;
CREATE OR REPLACE FUNCTION canal_no_espaco() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF (SELECT espaco FROM categorias WHERE id = NEW.categoria_id)
     <> (SELECT espaco FROM categorias WHERE id = OLD.categoria_id) THEN
    RAISE EXCEPTION 'canal não troca de espaço' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER canais_espaco BEFORE UPDATE OF categoria_id ON canais
  FOR EACH ROW EXECUTE FUNCTION canal_no_espaco();
CREATE FUNCTION sem_acesso_na_ia() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF EXISTS (SELECT FROM categorias g WHERE g.espaco = 'ia' AND g.id = coalesce(NEW.categoria_id,
               (SELECT categoria_id FROM canais WHERE id = NEW.canal_id))) THEN
    RAISE EXCEPTION 'o espaço IA não tem lista de acesso' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER acessos_espaco BEFORE INSERT OR UPDATE ON acessos
  FOR EACH ROW EXECUTE FUNCTION sem_acesso_na_ia();
ALTER TABLE categorias DROP COLUMN grupo_leitura;
ALTER TABLE canais DROP COLUMN grupo_leitura;
ALTER TABLE usuarios DROP COLUMN administrador;

-- Quem entra num grupo do AD vinculado a equipe que revela fica registrado em cada segredo, para o
-- responsável ver. Vale para a entrada e para a sincronia; o vínculo novo é avisado pela API.
CREATE FUNCTION avisar_entrada_pelo_ad() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE antes uuid[] := '{}';
BEGIN
  IF TG_OP = 'UPDATE' THEN antes := OLD.grupos_ad; END IF;
  PERFORM auditar(NULL, 'segredo.novo_revelador', 'segredo:' || r.segredo_id,
      jsonb_build_object('equipe', r.equipe_id, 'pessoas', ARRAY[NEW.id]))
    FROM reveladores r
    WHERE EXISTS (SELECT FROM equipe_ad a WHERE a.equipe_id = r.equipe_id
            AND a.guid = ANY (NEW.grupos_ad) AND NOT a.guid = ANY (antes))
      AND NOT EXISTS (SELECT FROM equipe_ad a WHERE a.equipe_id = r.equipe_id AND a.guid = ANY (antes))
      AND NOT EXISTS (SELECT FROM equipe_membros m
            WHERE m.equipe_id = r.equipe_id AND m.usuario_id = NEW.id);
  RETURN NULL;
END $$;
REVOKE EXECUTE ON FUNCTION avisar_entrada_pelo_ad() FROM PUBLIC;
CREATE TRIGGER usuarios_avisar_ad AFTER INSERT OR UPDATE OF grupos_ad ON usuarios
  FOR EACH ROW EXECUTE FUNCTION avisar_entrada_pelo_ad();

-- Só a troca do valor muda `trocado_em`: acrescentar impressão antes do cofre não diz que trocou.
DROP TRIGGER segredo_auditar ON segredos;
CREATE TRIGGER segredo_auditar AFTER INSERT OR UPDATE OF trocado_em ON segredos
  FOR EACH ROW EXECUTE FUNCTION auditar_segredo();
