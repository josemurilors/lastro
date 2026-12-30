-- Dois espaços, Humano e IA (docs/espacos.md). O espaço passa a ser do grupo; o canal herda.

ALTER TABLE categorias ADD COLUMN espaco text NOT NULL DEFAULT 'humano' CHECK (espaco IN ('humano', 'ia'));
ALTER TABLE categorias ADD CONSTRAINT categorias_ia_sem_quem_ve CHECK (espaco <> 'ia' OR grupo_leitura IS NULL);
DROP INDEX categorias_nome;
CREATE UNIQUE INDEX categorias_nome ON categorias (espaco, lower(nome));

-- Só para a lista Pessoas: a permissão sai dos grupos da sessão, nunca desta coluna.
ALTER TABLE usuarios ADD COLUMN administrador boolean NOT NULL DEFAULT false;

-- Cada grupo com canal hermes ganha um grupo de mesmo nome na IA; documentos seguem com o canal.
INSERT INTO categorias (nome, ordem, arquivada_em, espaco)
  SELECT g.nome, g.ordem, g.arquivada_em, 'ia' FROM categorias g
  WHERE EXISTS (SELECT FROM canais c WHERE c.categoria_id = g.id AND c.espaco = 'hermes');
UPDATE canais c SET categoria_id = n.id, grupo_leitura = NULL
  FROM categorias o JOIN categorias n ON n.espaco = 'ia' AND lower(n.nome) = lower(o.nome)
  WHERE o.id = c.categoria_id AND o.espaco = 'humano' AND c.espaco = 'hermes';
ALTER TABLE canais DROP COLUMN espaco;

CREATE FUNCTION canal_no_espaco() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
  destino text;
BEGIN
  SELECT espaco INTO destino FROM categorias WHERE id = NEW.categoria_id;
  IF destino = 'ia' AND NEW.grupo_leitura IS NOT NULL THEN
    RAISE EXCEPTION 'canal do espaço IA não tem quem vê' USING ERRCODE = 'check_violation';
  END IF;
  IF TG_OP = 'UPDATE' AND destino <> (SELECT espaco FROM categorias WHERE id = OLD.categoria_id) THEN
    RAISE EXCEPTION 'canal não troca de espaço' USING ERRCODE = 'check_violation';
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER canais_espaco BEFORE INSERT OR UPDATE ON canais
  FOR EACH ROW EXECUTE FUNCTION canal_no_espaco();
CREATE TRIGGER categorias_espaco_fixo BEFORE UPDATE OF espaco ON categorias
  FOR EACH STATEMENT EXECUTE FUNCTION barrar();

GRANT INSERT (espaco) ON categorias TO lastro_app;
GRANT INSERT (administrador), UPDATE (administrador) ON usuarios TO lastro_app;
GRANT UPDATE (estado_revisao) ON documentos TO lastro_app;
