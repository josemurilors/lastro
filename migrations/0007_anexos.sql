CREATE TABLE anexos (
    id text PRIMARY KEY,
    documento_id bigint REFERENCES documentos(id),
    autor_id bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
    tipo text NOT NULL CHECK (tipo IN ('image/png', 'image/jpeg', 'image/webp')),
    largura integer NOT NULL CHECK (largura > 0),
    altura integer NOT NULL CHECK (altura > 0),
    tamanho integer NOT NULL CHECK (tamanho > 0),
    sha256 bytea NOT NULL,
    conteudo bytea,
    criado_em timestamptz NOT NULL DEFAULT clock_timestamp(),
    apagado_em timestamptz,
    apagado_por bigint REFERENCES usuarios ON DELETE RESTRICT,
    CHECK ((conteudo IS NOT NULL AND apagado_em IS NULL AND apagado_por IS NULL)
        OR (conteudo IS NULL AND apagado_em IS NOT NULL AND apagado_por IS NOT NULL))
);
CREATE INDEX anexos_pendentes ON anexos (criado_em) WHERE documento_id IS NULL AND apagado_em IS NULL;
CREATE INDEX anexos_documento ON anexos (documento_id);

CREATE TABLE anexos_envios (
    autor_id bigint NOT NULL REFERENCES usuarios ON DELETE RESTRICT,
    criado_em timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX anexos_envios_autor ON anexos_envios (autor_id, criado_em);
CREATE INDEX anexos_envios_hora ON anexos_envios (criado_em);
GRANT SELECT, INSERT, UPDATE, DELETE ON anexos TO lastro_app;
GRANT SELECT, INSERT, DELETE ON anexos_envios TO lastro_app;
