-- Os papéis lastro_dono, lastro_app e lastro_copia vêm de infra/postgres/00-papeis.sh.
-- SQLSTATE próprios: DT409 base desatualizada, DT403 autor inativo, DT404 inexistente,
-- DT423 operação barrada.

CREATE EXTENSION unaccent;
CREATE TEXT SEARCH CONFIGURATION pt_sem_acento (COPY = portuguese);
ALTER TEXT SEARCH CONFIGURATION pt_sem_acento
  ALTER MAPPING FOR hword, hword_part, word WITH unaccent, portuguese_stem;

CREATE TABLE usuarios (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  guid_ad       uuid UNIQUE,
  login         text NOT NULL CHECK (btrim(login) <> ''),
  nome          text NOT NULL,
  tipo          text NOT NULL CHECK (tipo IN ('pessoa', 'local')),
  ativo         boolean NOT NULL DEFAULT true,
  desativado_em timestamptz,
  criado_em     timestamptz NOT NULL DEFAULT now(),
  CHECK ((tipo = 'local') = (guid_ad IS NULL)),
  CHECK (ativo = (desativado_em IS NULL))
);
CREATE UNIQUE INDEX usuarios_login_ativo ON usuarios (lower(login)) WHERE ativo;
CREATE UNIQUE INDEX usuarios_conta_local ON usuarios (tipo) WHERE tipo = 'local';

CREATE TABLE documentos (
  id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  espaco         text NOT NULL DEFAULT 'humano' CHECK (espaco IN ('humano', 'hermes')),
  tipo           text NOT NULL CHECK (tipo IN ('registro', 'doc', 'runbook')),
  titulo         text NOT NULL DEFAULT '',
  busca          tsvector,
  revisao_atual  integer NOT NULL DEFAULT 0,
  liberado_ia    boolean NOT NULL DEFAULT false,
  estado_revisao text NOT NULL DEFAULT 'nao_revisado'
                 CHECK (estado_revisao IN ('nao_revisado', 'revisado')),
  criado_por     bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  criado_em      timestamptz NOT NULL DEFAULT now(),
  arquivado_em   timestamptz
);
CREATE INDEX documentos_busca ON documentos USING gin (busca);

CREATE TABLE revisoes (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  documento_id  bigint NOT NULL REFERENCES documentos,
  numero        integer NOT NULL,
  base_numero   integer NOT NULL CHECK (base_numero >= 0),
  autor_id      bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  titulo        text NOT NULL,
  conteudo      text NOT NULL,
  resumo        text NOT NULL DEFAULT '',
  linhas_mais   integer NOT NULL DEFAULT 0 CHECK (linhas_mais >= 0),
  linhas_menos  integer NOT NULL DEFAULT 0 CHECK (linhas_menos >= 0),
  restaurada_de integer,
  sal           bytea, -- nulo só depois de expurgada
  hash          bytea NOT NULL,
  criada_em     timestamptz NOT NULL DEFAULT now(),
  expurgada_em  timestamptz,
  UNIQUE (documento_id, numero),
  CHECK (numero = base_numero + 1),
  CHECK ((sal IS NULL) = (expurgada_em IS NOT NULL))
);

CREATE TABLE links (
  origem_id  bigint NOT NULL REFERENCES documentos,
  texto_alvo text NOT NULL,
  destino_id bigint REFERENCES documentos,
  PRIMARY KEY (origem_id, texto_alvo)
);

CREATE TABLE segredos (
  id            text PRIMARY KEY DEFAULT substr(replace(gen_random_uuid()::text, '-', ''), 1, 8)
                CHECK (length(id) = 8),
  rotulo        text NOT NULL,
  tipo          text NOT NULL,
  caminho_cofre text NOT NULL UNIQUE,
  grupo_leitura text NOT NULL,
  impressoes    bytea[] NOT NULL DEFAULT '{}',
  criado_por    bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  alterado_por  bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  trocado_em    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX segredos_impressoes ON segredos USING gin (impressoes);

CREATE TABLE auditoria (
  seq           bigint PRIMARY KEY,
  quando        timestamptz NOT NULL,
  ator_id       bigint REFERENCES usuarios ON DELETE RESTRICT,
  acao          text NOT NULL,
  objeto        text NOT NULL,
  detalhes      jsonb NOT NULL,
  hash_anterior bytea,
  hash          bytea NOT NULL
);

-- Serialização canônica: array jsonb, horário em UTC com formato fixo.
CREATE FUNCTION hash_auditoria(a auditoria) RETURNS bytea
LANGUAGE sql STABLE AS $$
  SELECT sha256(convert_to(jsonb_build_array(
    a.seq,
    to_char(a.quando AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
    a.ator_id, a.acao, a.objeto, a.detalhes,
    encode(a.hash_anterior, 'hex')
  )::text, 'UTF8'))
$$;

CREATE FUNCTION auditar(p_ator bigint, p_acao text, p_objeto text, p_detalhes jsonb DEFAULT '{}')
RETURNS bigint
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  linha auditoria;
BEGIN
  PERFORM pg_advisory_xact_lock(hashtext('auditoria'));
  SELECT a.seq, a.hash INTO linha.seq, linha.hash_anterior FROM auditoria a ORDER BY a.seq DESC LIMIT 1;
  linha.seq := coalesce(linha.seq, 0) + 1;
  linha.quando := clock_timestamp();
  linha.ator_id := p_ator;
  linha.acao := p_acao;
  linha.objeto := p_objeto;
  linha.detalhes := coalesce(p_detalhes, '{}');
  linha.hash := hash_auditoria(linha);
  INSERT INTO auditoria VALUES (linha.*);
  RETURN linha.seq;
END $$;

-- Não detecta remoção das últimas linhas: a cadeia que sobra continua íntegra.
CREATE FUNCTION verificar_auditoria() RETURNS bigint
LANGUAGE plpgsql STABLE AS $$
DECLARE
  a auditoria;
  esperado bigint := 1;
  anterior bytea;
BEGIN
  FOR a IN SELECT * FROM auditoria ORDER BY seq LOOP
    IF a.seq <> esperado
       OR a.hash_anterior IS DISTINCT FROM anterior
       OR a.hash IS DISTINCT FROM hash_auditoria(a) THEN
      RETURN esperado;
    END IF;
    esperado := esperado + 1;
    anterior := a.hash;
  END LOOP;
  RETURN NULL;
END $$;

CREATE FUNCTION barrar() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION '% em % não é permitido', TG_OP, TG_TABLE_NAME USING ERRCODE = 'DT423';
END $$;
CREATE TRIGGER auditoria_imutavel BEFORE UPDATE OR DELETE OR TRUNCATE ON auditoria
  FOR EACH STATEMENT EXECUTE FUNCTION barrar();
CREATE TRIGGER usuarios_permanentes BEFORE DELETE OR TRUNCATE ON usuarios
  FOR EACH STATEMENT EXECUTE FUNCTION barrar();

CREATE FUNCTION hash_revisao(r revisoes) RETURNS bytea
LANGUAGE sql STABLE AS $$
  SELECT sha256(convert_to(jsonb_build_array(
    encode(r.sal, 'hex'), r.documento_id, r.numero, r.autor_id, r.titulo, r.conteudo, r.resumo
  )::text, 'UTF8'))
$$;

CREATE FUNCTION aplicar_revisao() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  -- FOR SHARE segura uma desativação concorrente até o fim desta transação.
  PERFORM 1 FROM usuarios WHERE id = NEW.autor_id AND ativo FOR SHARE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'autor % inativo ou inexistente', NEW.autor_id USING ERRCODE = 'DT403';
  END IF;

  NEW.criada_em := now();
  NEW.expurgada_em := NULL;
  NEW.sal := uuid_send(gen_random_uuid());
  NEW.hash := hash_revisao(NEW);

  -- A trava da linha serializa os concorrentes; o segundo reavalia o WHERE e não acha nada.
  UPDATE documentos SET
    revisao_atual = NEW.numero,
    titulo = NEW.titulo,
    busca = setweight(to_tsvector('pt_sem_acento', NEW.titulo), 'A')
         || setweight(to_tsvector('pt_sem_acento', NEW.conteudo), 'B')
  WHERE id = NEW.documento_id AND revisao_atual = NEW.base_numero;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'documento % não está na revisão %', NEW.documento_id, NEW.base_numero
      USING ERRCODE = 'DT409';
  END IF;

  PERFORM auditar(
    NEW.autor_id,
    CASE WHEN NEW.restaurada_de IS NOT NULL THEN 'documento.restaurado'
         WHEN NEW.base_numero = 0 THEN 'documento.criado'
         ELSE 'documento.editado' END,
    'documento:' || NEW.documento_id,
    jsonb_build_object('numero', NEW.numero, 'restaurada_de', NEW.restaurada_de,
                       'hash', encode(NEW.hash, 'hex')));
  RETURN NEW;
END $$;
CREATE TRIGGER revisao_aplicar BEFORE INSERT ON revisoes
  FOR EACH ROW EXECUTE FUNCTION aplicar_revisao();

CREATE FUNCTION arquivar_documento(p_doc bigint, p_ator bigint, p_arquivar boolean) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  UPDATE documentos
  SET arquivado_em = CASE WHEN p_arquivar THEN coalesce(arquivado_em, now()) END
  WHERE id = p_doc;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'documento % não existe', p_doc USING ERRCODE = 'DT404';
  END IF;
  PERFORM auditar(p_ator,
    CASE WHEN p_arquivar THEN 'documento.arquivado' ELSE 'documento.reativado' END,
    'documento:' || p_doc);
END $$;

CREATE FUNCTION definir_usuario_ativo(p_usuario bigint, p_ativo boolean, p_motivo text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  UPDATE usuarios
  SET ativo = p_ativo, desativado_em = CASE WHEN NOT p_ativo THEN now() END
  WHERE id = p_usuario AND ativo <> p_ativo;
  IF NOT FOUND THEN
    IF NOT EXISTS (SELECT FROM usuarios WHERE id = p_usuario) THEN
      RAISE EXCEPTION 'usuário % não existe', p_usuario USING ERRCODE = 'DT404';
    END IF;
    RETURN; -- já estava nesse estado: não audita
  END IF;
  -- A assinatura não tem ator: fica nulo (sistema).
  PERFORM auditar(NULL,
    CASE WHEN p_ativo THEN 'usuario.reativado' ELSE 'usuario.desativado' END,
    'usuario:' || p_usuario,
    jsonb_build_object('motivo', p_motivo));
END $$;

-- Só lastro_dono. Mantém o hash e apaga o sal: sem ele o hash não serve para adivinhar o texto.
CREATE FUNCTION expurgar_revisoes(p_doc bigint, p_de integer, p_ate integer, p_ator bigint, p_motivo text)
RETURNS integer
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  atual integer;
  total integer;
BEGIN
  SELECT revisao_atual INTO atual FROM documentos WHERE id = p_doc FOR UPDATE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'documento % não existe', p_doc USING ERRCODE = 'DT404';
  END IF;
  IF atual BETWEEN p_de AND p_ate THEN
    RAISE EXCEPTION 'a revisão atual não pode ser expurgada' USING ERRCODE = 'DT423';
  END IF;
  UPDATE revisoes SET
    titulo = '[expurgado]', conteudo = '[expurgado]', resumo = '[expurgado]',
    sal = NULL, expurgada_em = now()
  WHERE documento_id = p_doc AND numero BETWEEN p_de AND p_ate;
  GET DIAGNOSTICS total = ROW_COUNT;
  PERFORM auditar(p_ator, 'revisoes.expurgadas', 'documento:' || p_doc,
    jsonb_build_object('de', p_de, 'ate', p_ate, 'total', total, 'motivo', p_motivo));
  RETURN total;
END $$;

-- Cada revisão tem de ter exatamente um evento de criação, com o mesmo autor e hash.
-- Devolve também o evento cuja revisão sumiu. Vale enquanto verificar_auditoria() não acusar nada.
CREATE FUNCTION verificar_revisoes() RETURNS TABLE (documento_id bigint, numero integer)
LANGUAGE sql STABLE AS $$
  WITH evento AS (
    SELECT a.objeto, a.detalhes ->> 'numero' AS numero, a.ator_id, a.detalhes ->> 'hash' AS hash
    FROM auditoria a
    WHERE a.acao IN ('documento.criado', 'documento.editado', 'documento.restaurado')
  )
  SELECT r.documento_id, r.numero
  FROM revisoes r
  LEFT JOIN evento e ON e.objeto = 'documento:' || r.documento_id AND e.numero = r.numero::text
  GROUP BY r.id
  HAVING count(e.objeto) <> 1
    OR NOT coalesce(bool_and(e.ator_id = r.autor_id AND e.hash = encode(r.hash, 'hex')), false)
    OR CASE
         WHEN r.expurgada_em IS NULL THEN r.hash IS DISTINCT FROM hash_revisao(r)
         ELSE r.sal IS NOT NULL
           OR (r.titulo, r.conteudo, r.resumo) IS DISTINCT FROM ('[expurgado]', '[expurgado]', '[expurgado]')
           OR NOT EXISTS (
             SELECT FROM auditoria x
             WHERE x.acao = 'revisoes.expurgadas' AND x.objeto = 'documento:' || r.documento_id
               AND x.detalhes -> 'de' <= to_jsonb(r.numero) AND x.detalhes -> 'ate' >= to_jsonb(r.numero))
       END
  UNION
  SELECT split_part(e.objeto, ':', 2)::bigint, e.numero::integer
  FROM evento e
  WHERE e.objeto ~ '^documento:[0-9]{1,18}$' AND e.numero ~ '^[0-9]{1,9}$'
    AND NOT EXISTS (
      SELECT FROM revisoes r
      WHERE e.objeto = 'documento:' || r.documento_id AND e.numero = r.numero::text)
  ORDER BY 1, 2
$$;

CREATE FUNCTION auditar_segredo() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  PERFORM auditar(NEW.alterado_por,
    CASE WHEN TG_OP = 'INSERT' THEN 'segredo.criado' ELSE 'segredo.trocado' END,
    'segredo:' || NEW.id,
    jsonb_build_object('rotulo', NEW.rotulo, 'tipo', NEW.tipo, 'grupo_leitura', NEW.grupo_leitura));
  RETURN NULL;
END $$;
CREATE TRIGGER segredo_auditar AFTER INSERT OR UPDATE ON segredos
  FOR EACH ROW EXECUTE FUNCTION auditar_segredo();

REVOKE EXECUTE ON FUNCTION
  auditar(bigint, text, text, jsonb),
  aplicar_revisao(),
  arquivar_documento(bigint, bigint, boolean),
  definir_usuario_ativo(bigint, boolean, text),
  expurgar_revisoes(bigint, integer, integer, bigint, text),
  auditar_segredo()
FROM PUBLIC;
GRANT EXECUTE ON FUNCTION
  auditar(bigint, text, text, jsonb),
  arquivar_documento(bigint, bigint, boolean),
  definir_usuario_ativo(bigint, boolean, text)
TO lastro_app;

-- Privilégios por coluna: o que a API não lista aqui só muda por função ou trigger.
GRANT USAGE ON SCHEMA public TO lastro_app;
GRANT SELECT ON usuarios, documentos, revisoes, links, segredos, auditoria TO lastro_app;
GRANT INSERT (guid_ad, login, nome, tipo), UPDATE (login, nome) ON usuarios TO lastro_app;
GRANT INSERT (espaco, tipo, criado_por) ON documentos TO lastro_app;
GRANT INSERT ON revisoes TO lastro_app;
GRANT INSERT, UPDATE, DELETE ON links TO lastro_app;
GRANT INSERT, UPDATE (rotulo, tipo, grupo_leitura, impressoes, alterado_por, trocado_em) ON segredos TO lastro_app;
