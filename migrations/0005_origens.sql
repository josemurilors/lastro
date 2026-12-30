-- De onde veio cada documento levado ou trazido por pacote (docs/pacote.md): importar de novo
-- atualiza em vez de duplicar, e o hash diz se alguém mexeu aqui desde então.
CREATE TABLE origens (
  pacote text NOT NULL,
  caminho text NOT NULL,
  documento_id bigint NOT NULL REFERENCES documentos,
  hash text NOT NULL,
  -- Só o pacote usa; guardado para a exportação devolver o mesmo arquivo.
  revisar_em text,
  PRIMARY KEY (pacote, caminho),
  UNIQUE (pacote, documento_id)
);
GRANT SELECT, INSERT, UPDATE, DELETE ON origens TO lastro_app;
