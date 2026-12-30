-- Grupos de canais ("categorias") e canais. Todo documento pertence a um canal; o espaço passa
-- a ser do canal. grupo_leitura nulo: todos os que entram (canal: herda da categoria).

CREATE TABLE categorias (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nome          text NOT NULL CHECK (btrim(nome) <> ''),
  ordem         integer NOT NULL DEFAULT 0,
  grupo_leitura text CHECK (btrim(grupo_leitura) <> ''),
  arquivada_em  timestamptz,
  criado_por    bigint REFERENCES usuarios ON DELETE RESTRICT, -- nulo: criada pela migração
  criado_em     timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX categorias_nome ON categorias (lower(nome));

CREATE TABLE canais (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  categoria_id  bigint NOT NULL REFERENCES categorias ON DELETE RESTRICT,
  nome          text NOT NULL CHECK (btrim(nome) <> ''),
  espaco        text NOT NULL DEFAULT 'humano' CHECK (espaco IN ('humano', 'hermes')),
  grupo_leitura text CHECK (btrim(grupo_leitura) <> ''),
  ordem         integer NOT NULL DEFAULT 0,
  arquivado_em  timestamptz,
  criado_por    bigint REFERENCES usuarios ON DELETE RESTRICT,
  criado_em     timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX canais_nome ON canais (categoria_id, lower(nome));

INSERT INTO categorias (nome) VALUES ('Geral');
INSERT INTO canais (categoria_id, nome) SELECT id, 'geral' FROM categorias;

ALTER TABLE documentos ADD COLUMN canal_id bigint REFERENCES canais ON DELETE RESTRICT;
INSERT INTO canais (categoria_id, nome, espaco)
  SELECT id, 'geral-hermes', 'hermes' FROM categorias
  WHERE EXISTS (SELECT FROM documentos WHERE espaco = 'hermes');
UPDATE documentos d SET canal_id = c.id FROM canais c WHERE c.espaco = d.espaco;
ALTER TABLE documentos ALTER COLUMN canal_id SET NOT NULL;
ALTER TABLE documentos DROP COLUMN espaco;
CREATE INDEX documentos_canal ON documentos (canal_id, id);

-- Segredo nascido num canal só aparece para quem também enxerga o canal: o rótulo leva o título.
ALTER TABLE segredos ADD COLUMN canal_id bigint REFERENCES canais ON DELETE RESTRICT;

GRANT SELECT ON categorias, canais TO lastro_app;
GRANT INSERT (nome, ordem, grupo_leitura, criado_por), UPDATE (nome, ordem, grupo_leitura, arquivada_em)
  ON categorias TO lastro_app;
GRANT INSERT (categoria_id, nome, espaco, grupo_leitura, ordem, criado_por),
      UPDATE (categoria_id, nome, grupo_leitura, ordem, arquivado_em) ON canais TO lastro_app;
GRANT INSERT (canal_id), UPDATE (canal_id) ON documentos TO lastro_app;
