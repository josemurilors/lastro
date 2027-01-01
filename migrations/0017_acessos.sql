-- Acesso a servidores (docs/acesso-a-servidores.md, etapa 1). As regras do pedido ficam aqui: nem a
-- API nem o executor conseguem trocar comando, reaproveitar aprovação ou executar sem auditoria.

CREATE TABLE servidores (
  id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nome       text NOT NULL CHECK (btrim(nome) <> '' AND length(nome) <= 100),
  versao     int NOT NULL DEFAULT 1,
  -- Endereço e usuário não começam com `-`: não podem virar opção do ssh.
  endereco   text NOT NULL CHECK (endereco ~ '^[A-Za-z0-9][A-Za-z0-9.:-]{0,252}$'),
  porta      int NOT NULL DEFAULT 22 CHECK (porta BETWEEN 1 AND 65535),
  usuario    text NOT NULL CHECK (usuario ~ '^[a-z_][a-z0-9_-]{0,31}$'),
  -- Chave pública do host: `tipo base64`, uma linha só.
  chave_host text NOT NULL CHECK (chave_host ~ '^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(256|384|521)) [A-Za-z0-9+/]+={0,2}$'),
  sistema    text NOT NULL CHECK (length(sistema) <= 100),
  descricao  text NOT NULL DEFAULT '' CHECK (length(descricao) <= 1000),
  -- Caminho da chave privada em maquinas/. A API só cria: trocar a chave é trocar o caminho.
  credencial text NOT NULL CHECK (credencial ~ '^[A-Za-z0-9_-]{1,64}$'),
  criado_por bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  criado_em  timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE UNIQUE INDEX servidores_nome ON servidores (lower(nome));

CREATE TABLE liberacoes_de_acesso (
  servidor_id  bigint NOT NULL REFERENCES servidores,
  ia_id        bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  liberado_por bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  liberado_em  timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (servidor_id, ia_id)
);

CREATE TABLE pedidos_de_acesso (
  id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  servidor_id     bigint NOT NULL REFERENCES servidores,
  servidor_versao int NOT NULL,
  ia_id           bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
  token_id        bigint NOT NULL REFERENCES tokens,
  comando         text NOT NULL CHECK (btrim(comando) <> '' AND length(comando) <= 10000),
  motivo          text NOT NULL DEFAULT '' CHECK (length(motivo) <= 1000),
  criado_em       timestamptz NOT NULL DEFAULT clock_timestamp(),
  estado          text NOT NULL DEFAULT 'pendente' CHECK (estado IN
    ('pendente', 'aprovado', 'recusado', 'cancelado', 'executando', 'concluido', 'falhou', 'desconhecido')),
  decidido_por    bigint REFERENCES usuarios ON DELETE RESTRICT,
  decidido_em     timestamptz,
  executor        text,
  iniciado_em     timestamptz,
  terminado_em    timestamptz,
  codigo_saida    int,
  saida           text,
  erro            text,
  cortado         boolean NOT NULL DEFAULT false,
  -- O que o Lastro diz sobre o pedido (por que cancelou, falhou ou reteve a saída).
  falha           text
);
CREATE UNIQUE INDEX pedidos_um_por_servidor ON pedidos_de_acesso (servidor_id) WHERE estado = 'executando';
CREATE INDEX pedidos_abertos ON pedidos_de_acesso (estado) WHERE estado IN ('pendente', 'aprovado', 'executando');

CREATE FUNCTION servidor_versionar() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF TG_OP = 'INSERT' THEN
    NEW.versao := 1;
  ELSIF to_jsonb(NEW) - 'versao' IS DISTINCT FROM to_jsonb(OLD) - 'versao' THEN
    NEW.versao := OLD.versao + 1;
  ELSE
    NEW.versao := OLD.versao;
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER servidores_versao BEFORE INSERT OR UPDATE ON servidores
  FOR EACH ROW EXECUTE FUNCTION servidor_versionar();

CREATE FUNCTION servidor_depois() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF TG_OP = 'UPDATE' THEN
    IF NEW.versao = OLD.versao THEN RETURN NULL; END IF;
    UPDATE pedidos_de_acesso SET estado = 'cancelado', falha = 'o cadastro do servidor mudou'
      WHERE servidor_id = NEW.id AND estado IN ('pendente', 'aprovado');
  END IF;
  PERFORM auditar(coalesce(nullif(current_setting('lastro.ator', true), '')::bigint, NEW.criado_por),
    CASE WHEN TG_OP = 'INSERT' THEN 'servidor.cadastrado' ELSE 'servidor.alterado' END,
    'servidor:' || NEW.id,
    jsonb_build_object('nome', NEW.nome, 'versao', NEW.versao, 'endereco', NEW.endereco,
                       'porta', NEW.porta, 'usuario', NEW.usuario));
  RETURN NULL;
END $$;
CREATE TRIGGER servidores_depois AFTER INSERT OR UPDATE ON servidores
  FOR EACH ROW EXECUTE FUNCTION servidor_depois();

CREATE FUNCTION liberacao_conferir() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF NOT EXISTS (SELECT FROM usuarios WHERE id = NEW.ia_id AND ia)
     OR NOT EXISTS (SELECT FROM usuarios WHERE id = NEW.liberado_por AND NOT ia AND ativo) THEN
    RAISE EXCEPTION 'liberação é de uma pessoa para uma IA' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER liberacoes_conferir BEFORE INSERT OR UPDATE ON liberacoes_de_acesso
  FOR EACH ROW EXECUTE FUNCTION liberacao_conferir();

CREATE FUNCTION liberacao_auditar() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  l liberacoes_de_acesso;
BEGIN
  IF TG_OP = 'DELETE' THEN
    l := OLD;
    -- Antes da auditoria: a trava dela vem sempre depois da trava do pedido.
    UPDATE pedidos_de_acesso SET estado = 'cancelado', falha = 'a IA perdeu a liberação'
      WHERE servidor_id = l.servidor_id AND ia_id = l.ia_id AND estado IN ('pendente', 'aprovado');
  ELSE
    l := NEW;
  END IF;
  PERFORM auditar(coalesce(nullif(current_setting('lastro.ator', true), '')::bigint, l.liberado_por),
    CASE WHEN TG_OP = 'DELETE' THEN 'servidor.retirado' ELSE 'servidor.liberado' END,
    'servidor:' || l.servidor_id, jsonb_build_object('ia_id', l.ia_id));
  RETURN NULL;
END $$;
CREATE TRIGGER liberacoes_auditar AFTER INSERT OR DELETE ON liberacoes_de_acesso
  FOR EACH ROW EXECUTE FUNCTION liberacao_auditar();

-- Por que um pedido aprovado não pode executar agora; nulo se pode.
CREATE FUNCTION acesso_impedimento(p pedidos_de_acesso) RETURNS text
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
  SELECT CASE
    WHEN p.decidido_em IS NULL OR p.decidido_em <= clock_timestamp() - interval '10 minutes'
      THEN 'a aprovação venceu'
    WHEN NOT EXISTS (SELECT FROM servidores s WHERE s.id = p.servidor_id AND s.versao = p.servidor_versao)
      THEN 'o cadastro do servidor mudou'
    WHEN NOT EXISTS (SELECT FROM liberacoes_de_acesso l WHERE l.servidor_id = p.servidor_id AND l.ia_id = p.ia_id)
      THEN 'a IA não tem mais a liberação'
    WHEN NOT token_vigente(p.token_id, p.ia_id)
      THEN 'o token ou a IA não valem mais'
    WHEN NOT EXISTS (SELECT FROM usuarios u WHERE u.id = p.decidido_por AND u.ativo AND NOT u.ia)
      THEN 'quem aprovou não está ativo'
  END
$$;

-- A API só decide: executar e gravar resultado é das funções do executor, em que o current_user é o
-- dono. Sem SECURITY DEFINER de propósito.
CREATE FUNCTION pedido_da_api() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF current_user = 'lastro_app'
     AND (OLD.estado = 'executando' OR NEW.estado NOT IN ('aprovado', 'recusado', 'cancelado')) THEN
    RAISE EXCEPTION 'a API não executa pedidos' USING ERRCODE = 'insufficient_privilege';
  END IF;
  RETURN NEW;
END $$;

CREATE FUNCTION pedido_conferir() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  porque text;
BEGIN
  IF TG_OP = 'INSERT' THEN
    SELECT s.versao INTO NEW.servidor_versao FROM servidores s
      JOIN liberacoes_de_acesso l ON l.servidor_id = s.id AND l.ia_id = NEW.ia_id
      WHERE s.id = NEW.servidor_id FOR SHARE OF s, l;
    IF NOT FOUND THEN
      -- A mesma resposta para servidor inexistente e para IA sem liberação.
      RAISE EXCEPTION 'servidor inexistente' USING ERRCODE = 'check_violation';
    END IF;
    IF NOT token_vigente(NEW.token_id, NEW.ia_id)
       OR NOT EXISTS (SELECT FROM usuarios WHERE id = NEW.ia_id AND ia) THEN
      RAISE EXCEPTION 'token sem validade' USING ERRCODE = 'check_violation';
    END IF;
    NEW.criado_em := clock_timestamp();
    NEW.estado := 'pendente';
    NEW.decidido_por := NULL; NEW.decidido_em := NULL; NEW.executor := NULL;
    NEW.iniciado_em := NULL; NEW.terminado_em := NULL; NEW.codigo_saida := NULL;
    NEW.saida := NULL; NEW.erro := NULL; NEW.cortado := false; NEW.falha := NULL;
    RETURN NEW;
  END IF;

  IF NEW.estado = OLD.estado THEN
    -- Fora de uma mudança de estado, só se apaga a saída.
    IF to_jsonb(NEW) - 'saida' - 'erro' = to_jsonb(OLD) - 'saida' - 'erro'
       AND NEW.saida IS NULL AND NEW.erro IS NULL THEN
      RETURN NEW;
    END IF;
    RAISE EXCEPTION 'o pedido não muda' USING ERRCODE = 'DT423';
  END IF;

  IF (NEW.id, NEW.servidor_id, NEW.servidor_versao, NEW.ia_id, NEW.token_id, NEW.comando, NEW.motivo, NEW.criado_em)
     IS DISTINCT FROM
     (OLD.id, OLD.servidor_id, OLD.servidor_versao, OLD.ia_id, OLD.token_id, OLD.comando, OLD.motivo, OLD.criado_em)
     -- Entre parênteses: sem eles o plpgsql acharia que o THEN do CASE fecha o IF.
     OR NOT (CASE OLD.estado
       WHEN 'pendente' THEN NEW.estado IN ('aprovado', 'recusado', 'cancelado')
       WHEN 'aprovado' THEN NEW.estado IN ('executando', 'cancelado')
       WHEN 'executando' THEN NEW.estado IN ('concluido', 'falhou', 'desconhecido')
       ELSE false END) THEN
    RAISE EXCEPTION 'mudança de pedido não permitida' USING ERRCODE = 'DT423';
  END IF;

  IF NEW.estado IN ('aprovado', 'recusado') THEN
    IF NOT EXISTS (SELECT FROM usuarios WHERE id = NEW.decidido_por AND ativo AND NOT ia) THEN
      RAISE EXCEPTION 'só uma pessoa decide' USING ERRCODE = 'check_violation';
    END IF;
    PERFORM FROM servidores WHERE id = NEW.servidor_id AND versao = NEW.servidor_versao FOR SHARE;
    IF NOT FOUND AND NEW.estado = 'aprovado' THEN
      RAISE EXCEPTION 'o cadastro do servidor mudou' USING ERRCODE = 'DT409';
    END IF;
    NEW.decidido_em := clock_timestamp();
  ELSE
    NEW.decidido_por := OLD.decidido_por;
    NEW.decidido_em := OLD.decidido_em;
  END IF;
  IF NEW.estado = 'executando' THEN
    porque := acesso_impedimento(OLD);
    IF porque IS NOT NULL THEN
      RAISE EXCEPTION '%', porque USING ERRCODE = 'DT423';
    END IF;
    NEW.iniciado_em := clock_timestamp();
  ELSE
    NEW.executor := OLD.executor;
    NEW.iniciado_em := OLD.iniciado_em;
  END IF;
  NEW.terminado_em := CASE WHEN NEW.estado IN ('concluido', 'falhou', 'desconhecido') THEN clock_timestamp() END;
  RETURN NEW;
END $$;
CREATE TRIGGER pedidos_conferir BEFORE INSERT OR UPDATE ON pedidos_de_acesso
  FOR EACH ROW EXECUTE FUNCTION pedido_conferir();
CREATE TRIGGER pedidos_da_api BEFORE UPDATE ON pedidos_de_acesso
  FOR EACH ROW EXECUTE FUNCTION pedido_da_api();
CREATE TRIGGER pedidos_ficam BEFORE DELETE OR TRUNCATE ON pedidos_de_acesso
  FOR EACH STATEMENT EXECUTE FUNCTION barrar();

-- A auditoria sai na mesma transação da mudança: sem ela, o pedido não muda e nada executa.
CREATE FUNCTION pedido_auditar() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF TG_OP = 'UPDATE' AND NEW.estado = OLD.estado THEN RETURN NULL; END IF;
  PERFORM auditar(
    CASE WHEN NEW.estado IN ('aprovado', 'recusado') THEN NEW.decidido_por
         WHEN NEW.estado = 'cancelado' THEN nullif(current_setting('lastro.ator', true), '')::bigint
         ELSE NEW.ia_id END,
    CASE NEW.estado
      WHEN 'pendente' THEN 'pedido.criado'
      WHEN 'aprovado' THEN 'pedido.aprovado'
      WHEN 'recusado' THEN 'pedido.recusado'
      WHEN 'cancelado' THEN 'pedido.cancelado'
      WHEN 'executando' THEN 'pedido.iniciado'
      ELSE 'pedido.encerrado' END,
    'pedido:' || NEW.id,
    jsonb_build_object('ia_id', NEW.ia_id, 'pessoa_id', NEW.decidido_por, 'servidor_id', NEW.servidor_id,
      'comando_sha256', encode(sha256(convert_to(NEW.comando, 'UTF8')), 'hex'), 'estado', NEW.estado));
  RETURN NULL;
END $$;
CREATE TRIGGER pedidos_auditar AFTER INSERT OR UPDATE ON pedidos_de_acesso
  FOR EACH ROW EXECUTE FUNCTION pedido_auditar();

-- ---------------------------------------------------------------------------------------------
-- Tudo o que o executor faz no banco passa por estas quatro funções.

-- Consome uma aprovação ANTES de conectar e deixa na sessão uma trava que só cai com ela: é assim
-- que outro executor sabe se quem começou ainda está vivo.
CREATE FUNCTION acesso_reservar(p_executor text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  c record;
  p pedidos_de_acesso;
  porque text;
BEGIN
  FOR c IN SELECT a.id, a.servidor_id, a.ia_id FROM pedidos_de_acesso a
    WHERE a.estado = 'aprovado'
      AND NOT EXISTS (SELECT FROM pedidos_de_acesso x WHERE x.servidor_id = a.servidor_id AND x.estado = 'executando')
    ORDER BY a.decidido_em, a.id
  LOOP
    -- Servidor e liberação antes do pedido, na ordem de quem muda o cadastro ou retira a IA.
    PERFORM FROM servidores WHERE id = c.servidor_id FOR SHARE;
    PERFORM FROM liberacoes_de_acesso WHERE servidor_id = c.servidor_id AND ia_id = c.ia_id FOR SHARE;
    SELECT * INTO p FROM pedidos_de_acesso WHERE id = c.id AND estado = 'aprovado' FOR UPDATE SKIP LOCKED;
    CONTINUE WHEN NOT FOUND;
    PERFORM FROM tokens WHERE id = p.token_id FOR SHARE;
    PERFORM FROM usuarios WHERE id IN (p.ia_id, p.decidido_por) FOR SHARE;
    porque := acesso_impedimento(p);
    IF porque IS NOT NULL THEN
      UPDATE pedidos_de_acesso SET estado = 'cancelado', falha = porque WHERE id = p.id;
      CONTINUE;
    END IF;
    BEGIN
      UPDATE pedidos_de_acesso SET estado = 'executando', executor = p_executor WHERE id = p.id;
    EXCEPTION WHEN unique_violation THEN
      CONTINUE; -- outro executor pegou este servidor agora
    END;
    PERFORM pg_advisory_lock(hashtext('lastro_pedido'), p.id::int);
    RETURN (SELECT jsonb_build_object('id', p.id, 'comando', p.comando, 'endereco', s.endereco,
              'porta', s.porta, 'usuario', s.usuario, 'chave_host', s.chave_host, 'credencial', s.credencial)
            FROM servidores s WHERE s.id = p.servidor_id);
  END LOOP;
  RETURN NULL;
END $$;

CREATE FUNCTION acesso_concluir(p_id bigint, p_executor text, p_estado text, p_codigo int,
  p_saida text, p_erro text, p_cortado boolean, p_falha text) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  feito boolean;
BEGIN
  UPDATE pedidos_de_acesso SET estado = p_estado, codigo_saida = p_codigo, saida = p_saida,
    erro = p_erro, cortado = p_cortado, falha = p_falha
    WHERE id = p_id AND estado = 'executando' AND executor = p_executor;
  feito := FOUND;
  PERFORM pg_advisory_unlock(hashtext('lastro_pedido'), p_id::int);
  RETURN feito;
END $$;

-- Pedido em andamento sem dono vivo vira "desconhecido" e nunca volta a ser executado.
CREATE FUNCTION acesso_abandonados() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  r record;
  livre boolean;
BEGIN
  FOR r IN SELECT id, iniciado_em FROM pedidos_de_acesso WHERE estado = 'executando' LOOP
    livre := pg_try_advisory_lock(hashtext('lastro_pedido'), r.id::int);
    -- O comando dura no máximo 60 s: passados 10 min, nem uma conexão pendurada segura o servidor.
    IF livre OR r.iniciado_em < clock_timestamp() - interval '10 minutes' THEN
      UPDATE pedidos_de_acesso SET estado = 'desconhecido',
        falha = 'o executor parou no meio; o comando pode ter rodado' WHERE id = r.id AND estado = 'executando';
    END IF;
    IF livre THEN
      PERFORM pg_advisory_unlock(hashtext('lastro_pedido'), r.id::int);
    END IF;
  END LOOP;
END $$;

CREATE FUNCTION acesso_limpar() RETURNS void
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
  UPDATE pedidos_de_acesso SET saida = NULL, erro = NULL
  WHERE terminado_em < clock_timestamp() - interval '24 hours' AND (saida IS NOT NULL OR erro IS NOT NULL)
$$;

REVOKE EXECUTE ON FUNCTION servidor_depois(), liberacao_conferir(), liberacao_auditar(), pedido_conferir(),
  pedido_auditar(), acesso_impedimento(pedidos_de_acesso), acesso_reservar(text),
  acesso_concluir(bigint, text, text, int, text, text, boolean, text), acesso_abandonados(), acesso_limpar()
FROM PUBLIC;

-- A API cadastra, libera, pede e decide. O gatilho pedido_da_api a impede de executar ou concluir.
GRANT SELECT, INSERT (nome, endereco, porta, usuario, chave_host, sistema, descricao, credencial, criado_por),
  UPDATE (nome, endereco, porta, usuario, chave_host, sistema, descricao, credencial) ON servidores TO lastro_app;
GRANT SELECT, INSERT (servidor_id, ia_id, liberado_por), DELETE ON liberacoes_de_acesso TO lastro_app;
GRANT SELECT, INSERT (servidor_id, ia_id, token_id, comando, motivo), UPDATE (estado, decidido_por)
  ON pedidos_de_acesso TO lastro_app;

-- O papel lastro_executor pode não existir (instalação anterior a esta migração): infra/acessos.sh
-- o cria e chama esta função.
CREATE FUNCTION acessos_conceder() RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'lastro_executor') THEN
    GRANT USAGE ON SCHEMA public TO lastro_executor;
    GRANT EXECUTE ON FUNCTION acesso_reservar(text),
      acesso_concluir(bigint, text, text, int, text, text, boolean, text), acesso_abandonados(), acesso_limpar()
    TO lastro_executor;
    -- Só as impressões, para o filtro de senhas.
    GRANT SELECT (impressoes) ON segredos TO lastro_executor;
  END IF;
END $$;
REVOKE EXECUTE ON FUNCTION acessos_conceder() FROM PUBLIC;
SELECT acessos_conceder();
