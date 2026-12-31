-- Importar livros pela tela (docs/importar-livros.md). A prévia já vem sem valores suspeitos; o
-- arquivo original não é guardado. Uma por pessoa, apagada em 24 h.
CREATE TABLE importacoes (
    id text PRIMARY KEY,
    autor_id bigint NOT NULL UNIQUE REFERENCES usuarios ON DELETE RESTRICT,
    arquivo text NOT NULL,
    sha256 bytea NOT NULL,
    estado text NOT NULL DEFAULT 'convertendo' CHECK (estado IN ('convertendo', 'pronta', 'falhou')),
    resultado jsonb,
    erro text,
    criado_em timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE importacoes_envios (
    autor_id bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
    criado_em timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX importacoes_envios_autor ON importacoes_envios (autor_id, criado_em);
GRANT SELECT, INSERT, DELETE, UPDATE (estado, resultado, erro) ON importacoes TO lastro_app;
GRANT SELECT, INSERT, DELETE ON importacoes_envios TO lastro_app;

-- O canal de um livro guarda a identidade dele (origens.pacote) e o SHA-256 do arquivo: é por
-- aqui que "Atualizar este livro" o encontra.
ALTER TABLE canais ADD COLUMN livro text, ADD COLUMN livro_sha256 bytea;
GRANT UPDATE (livro, livro_sha256) ON canais TO lastro_app;
