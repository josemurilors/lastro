-- Linha que diz o que há no documento, usada pelo mapa. Sem GRANT de escrita por enquanto.
ALTER TABLE documentos ADD COLUMN descricao text CHECK (octet_length(descricao) <= 160);

-- Índice descartável. O corpo continua na revisão, com posições em bytes UTF-8.

CREATE TABLE memoria_trechos (
  documento_id bigint NOT NULL,
  revisao integer NOT NULL,
  inicio integer NOT NULL,
  fim integer NOT NULL CHECK (fim >= inicio),
  secao integer NOT NULL,
  termos text[] NOT NULL,
  PRIMARY KEY (documento_id, revisao, inicio),
  FOREIGN KEY (documento_id, revisao) REFERENCES revisoes (documento_id, numero) ON DELETE CASCADE
);

GRANT SELECT, INSERT, DELETE ON memoria_trechos TO lastro_app;

-- O expurgo é um UPDATE: a cascata da chave estrangeira não apaga os termos do texto expurgado.
CREATE FUNCTION memoria_esquecer() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
  DELETE FROM memoria_trechos WHERE (documento_id, revisao) = (NEW.documento_id, NEW.numero);
  RETURN NULL;
END $$;

CREATE TRIGGER revisoes_expurgo_memoria AFTER UPDATE OF expurgada_em ON revisoes
  FOR EACH ROW EXECUTE FUNCTION memoria_esquecer();

-- Vetor do trecho (f32 little-endian, norma 1) e o modelo que o calculou. Vazio: trecho sem corpo.
ALTER TABLE memoria_trechos
  ADD COLUMN vetor bytea,
  ADD COLUMN modelo text,
  ADD CONSTRAINT memoria_trechos_vetor CHECK ((vetor IS NULL) = (modelo IS NULL));

GRANT UPDATE (vetor, modelo) ON memoria_trechos TO lastro_app;
