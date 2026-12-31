-- Revogação, auditoria e limites da identidade de IA.

CREATE FUNCTION ia_sem_concessao() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF EXISTS (SELECT FROM usuarios WHERE id = NEW.usuario_id AND ia) THEN
    RAISE EXCEPTION 'identidade de IA não recebe permissão nem senha' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['equipe_membros', 'equipe_responsaveis', 'atribuicoes', 'acessos', 'reveladores', 'senhas_contas'] LOOP
    EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR UPDATE ON %I FOR EACH ROW EXECUTE FUNCTION ia_sem_concessao()',
                   t || '_sem_ia', t);
  END LOOP;
END $$;

CREATE FUNCTION definir_ator_auditoria(p_ator bigint) RETURNS text
LANGUAGE sql AS $$
  SELECT set_config('lastro.ator', p_ator::text, true)
$$;

CREATE FUNCTION auditar_ia() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  ator bigint := nullif(current_setting('lastro.ator', true), '')::bigint;
BEGIN
  IF TG_TABLE_NAME = 'tokens' THEN
    PERFORM auditar(ator,
      CASE WHEN TG_OP = 'INSERT' THEN 'token.criado' ELSE 'token.revogado' END,
      'token:' || NEW.id,
      jsonb_build_object('usuario_id', NEW.usuario_id, 'escopos', NEW.escopos,
                         'expira_em', NEW.expira_em));
  ELSIF TG_TABLE_NAME = 'ia_chaves' THEN
    PERFORM auditar(ator, 'ia.chaves', 'ia:chaves',
      jsonb_build_object('le_humanos', NEW.le_humanos, 'escreve', NEW.escreve));
  ELSIF TG_OP = 'INSERT' THEN
    PERFORM auditar(ator, 'ia.canal', 'canal:' || NEW.canal_id, '{"liberado": true}');
  ELSE
    PERFORM auditar(ator, 'ia.canal', 'canal:' || OLD.canal_id, '{"liberado": false}');
  END IF;
  RETURN NULL;
END $$;
REVOKE EXECUTE ON FUNCTION auditar_ia() FROM PUBLIC;
CREATE TRIGGER token_criado AFTER INSERT ON tokens FOR EACH ROW EXECUTE FUNCTION auditar_ia();
-- `usado_em` não passa por aqui: só a revogação.
CREATE TRIGGER token_revogado AFTER UPDATE OF revogado_em ON tokens
  FOR EACH ROW WHEN (OLD.revogado_em IS NULL AND NEW.revogado_em IS NOT NULL)
  EXECUTE FUNCTION auditar_ia();
CREATE TRIGGER ia_chaves_mudadas AFTER UPDATE ON ia_chaves
  FOR EACH ROW WHEN (OLD.le_humanos <> NEW.le_humanos OR OLD.escreve <> NEW.escreve)
  EXECUTE FUNCTION auditar_ia();
CREATE TRIGGER ia_canal_mudado AFTER INSERT OR DELETE ON ia_canais
  FOR EACH ROW EXECUTE FUNCTION auditar_ia();

CREATE FUNCTION token_vigente(p_token bigint, p_usuario bigint) RETURNS boolean
LANGUAGE sql AS $$
  SELECT EXISTS (
    SELECT FROM tokens t JOIN usuarios u ON u.id = t.usuario_id
    WHERE t.id = p_token AND t.usuario_id = p_usuario AND u.ativo
      AND (u.tipo <> 'pessoa' OR ad_fresco(u))
      AND t.revogado_em IS NULL AND t.expira_em > clock_timestamp())
$$;

CREATE FUNCTION revogacao_definitiva() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  IF NEW.revogado_em IS DISTINCT FROM OLD.revogado_em THEN
    RAISE EXCEPTION 'revogação não se desfaz' USING ERRCODE = 'DT423';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER token_revogado_fica BEFORE UPDATE ON tokens
  FOR EACH ROW WHEN (OLD.revogado_em IS NOT NULL) EXECUTE FUNCTION revogacao_definitiva();

-- Trave antes de alterar linhas, inclusive quando a revogação vem de outro gatilho.
CREATE FUNCTION serializar_revogacao() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  PERFORM pg_advisory_xact_lock(hashtext('permissoes'));
  RETURN NULL;
END $$;
CREATE TRIGGER tokens_fila BEFORE UPDATE OF revogado_em ON tokens
  FOR EACH STATEMENT EXECUTE FUNCTION serializar_revogacao();
CREATE TRIGGER usuarios_fila BEFORE UPDATE OF ativo ON usuarios
  FOR EACH STATEMENT EXECUTE FUNCTION serializar_revogacao();
CREATE TRIGGER senhas_contas_fila BEFORE UPDATE OF hash ON senhas_contas
  FOR EACH STATEMENT EXECUTE FUNCTION serializar_revogacao();
CREATE TRIGGER senha_local_fila BEFORE INSERT OR UPDATE ON senha_local
  FOR EACH STATEMENT EXECUTE FUNCTION serializar_revogacao();

-- A primeira subida registra a impressão atual. Só uma mudança posterior revoga.
CREATE TABLE arquivo_conta_local (
  unica boolean PRIMARY KEY DEFAULT true CHECK (unica),
  impressao bytea NOT NULL
);
GRANT SELECT, INSERT, UPDATE ON arquivo_conta_local TO lastro_app;
CREATE TRIGGER arquivo_conta_local_fila BEFORE UPDATE ON arquivo_conta_local
  FOR EACH STATEMENT EXECUTE FUNCTION serializar_revogacao();
CREATE TRIGGER arquivo_conta_local_revogar AFTER UPDATE ON arquivo_conta_local
  FOR EACH ROW WHEN (OLD.impressao IS DISTINCT FROM NEW.impressao)
  EXECUTE FUNCTION revogar_tokens();
