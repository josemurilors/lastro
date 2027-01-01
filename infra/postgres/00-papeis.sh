#!/usr/bin/env bash
# Roda uma vez, com o volume vazio: cria os papéis e o banco. Senhas lidas pelo psql, fora dos argumentos.
set -euo pipefail
psql -v ON_ERROR_STOP=1 -U postgres -d postgres <<'SQL'
\set dono `cat /run/secrets/senha_dono`
\set app `cat /run/secrets/senha_app`
\set copia `cat /run/secrets/senha_copia`
CREATE ROLE lastro_dono LOGIN PASSWORD :'dono';
CREATE ROLE lastro_app LOGIN PASSWORD :'app';
CREATE ROLE lastro_copia LOGIN PASSWORD :'copia';
-- Sem senha até infra/acessos.sh.
CREATE ROLE lastro_executor LOGIN;
GRANT pg_read_all_data TO lastro_copia;
CREATE DATABASE lastro OWNER lastro_dono;
SQL
