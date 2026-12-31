-- De onde saiu o que uma revisão diz (docs/fontes.md). O vínculo é da revisão e imutável como ela:
-- a API só lê e insere.

CREATE TABLE fontes (
  documento_id bigint NOT NULL,
  revisao integer NOT NULL,
  fonte_id bigint NOT NULL,
  fonte_revisao integer NOT NULL,
  PRIMARY KEY (documento_id, revisao, fonte_id, fonte_revisao),
  FOREIGN KEY (documento_id, revisao) REFERENCES revisoes (documento_id, numero) ON DELETE CASCADE,
  FOREIGN KEY (fonte_id, fonte_revisao) REFERENCES revisoes (documento_id, numero) ON DELETE CASCADE
);
CREATE INDEX fontes_fonte ON fontes (fonte_id, fonte_revisao);

GRANT SELECT, INSERT ON fontes TO lastro_app;

-- A chave estrangeira não basta contra o expurgo, que é um UPDATE. O `FOR SHARE` espera o expurgo
-- em andamento e relê a linha; chegando primeiro, é o expurgo que espera e depois apaga o vínculo.
-- Fonte expurgada não entra: quem insere conta as linhas. DEFINER: `lastro_app` não trava revisões.
CREATE FUNCTION fontes_conferir() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  PERFORM FROM revisoes WHERE (documento_id, numero) = (NEW.fonte_id, NEW.fonte_revisao)
    AND expurgada_em IS NULL FOR SHARE;
  IF NOT FOUND THEN
    RETURN NULL;
  END IF;
  RETURN NEW;
END $$;
REVOKE EXECUTE ON FUNCTION fontes_conferir() FROM PUBLIC;

CREATE TRIGGER fontes_so_de_revisao_viva BEFORE INSERT ON fontes
  FOR EACH ROW EXECUTE FUNCTION fontes_conferir();

-- Expurgar apaga os vínculos que saem da revisão e os que apontam para ela.
CREATE FUNCTION fontes_esquecer() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  DELETE FROM fontes WHERE (documento_id, revisao) = (NEW.documento_id, NEW.numero)
    OR (fonte_id, fonte_revisao) = (NEW.documento_id, NEW.numero);
  RETURN NULL;
END $$;

CREATE TRIGGER revisoes_expurgo_fontes AFTER UPDATE OF expurgada_em ON revisoes
  FOR EACH ROW EXECUTE FUNCTION fontes_esquecer();

-- Ordem das travas contra o `FOR SHARE` acima: quem grava tem a auditoria (a revisão nova é
-- auditada) e depois pede a revisão citada. O expurgo tem de pedir a auditoria antes de travar as
-- revisões, senão os dois se esperam. Por comando, antes de qualquer linha.
CREATE FUNCTION expurgo_na_fila_da_auditoria() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  PERFORM pg_advisory_xact_lock(hashtext('auditoria'));
  RETURN NULL;
END $$;

CREATE TRIGGER revisoes_expurgo_fila BEFORE UPDATE OF expurgada_em ON revisoes
  FOR EACH STATEMENT EXECUTE FUNCTION expurgo_na_fila_da_auditoria();
