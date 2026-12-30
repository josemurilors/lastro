-- Senha da conta local trocada pelo painel: só o hash. Vale enquanto `arquivo` for a impressão do
-- segredos/conta_local atual; refazer o arquivo (infra/conta-local.sh) devolve o acesso por ele.
CREATE TABLE senha_local (
  unica      boolean PRIMARY KEY DEFAULT true CHECK (unica),
  arquivo    bytea NOT NULL,
  hash       text NOT NULL CHECK (hash LIKE '$argon2id$%'),
  trocada_em timestamptz NOT NULL DEFAULT now()
);
GRANT SELECT, INSERT, UPDATE ON senha_local TO lastro_app;
