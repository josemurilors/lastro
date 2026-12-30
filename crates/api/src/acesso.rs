//! Quem pode o quê, num lugar só. A regra está nas funções SQL da migração 0006
//! (docs/permissoes.md); aqui só se lê o resultado, a cada pedido.

use sqlx::PgConnection;

use crate::{erro::Erro, estado::Estado, sessao::Sessao};

/// O que uma sessão alcança agora. Só `Visao::de` e `Visao::ler` constroem.
#[derive(sqlx::FromRow)]
pub struct Visao {
    pub usuario: i64,
    /// A conta de `infra/conta-local.sh`: vê tudo sem depender das tabelas.
    pub emergencia: bool,
    /// Papel Administrador (ou emergência). Não mostra canal restrito.
    pub administrador: bool,
    pub poderes: Vec<String>,
    /// Canais com pelo menos Ver.
    pub canais: Vec<i64>,
    pub escreve: Vec<i64>,
    pub gerencia: Vec<i64>,
    /// Grupos de canais com pelo menos Ver.
    pub categorias: Vec<i64>,
    pub gerencia_grupos: Vec<i64>,
    /// Segredos que pode revelar e trocar.
    pub segredos: Vec<String>,
}

impl Visao {
    pub async fn de(estado: &Estado, sessao: &Sessao) -> Result<Visao, Erro> {
        let mut conexao = estado.cfg.pool.acquire().await?;
        Self::ler(&mut conexao, sessao.usuario).await
    }

    /// Lê pela conexão dada: dentro de uma transação, vale o que ela já gravou.
    pub async fn ler(conexao: &mut PgConnection, usuario: i64) -> Result<Visao, Erro> {
        let visao = sqlx::query_as(
            "WITH c AS MATERIALIZED (SELECT * FROM niveis_de_canal($1)),
                  g AS MATERIALIZED (SELECT * FROM niveis_de_grupo($1))
             SELECT u.id AS usuario, u.emergencia, administrador(u.id) AS administrador,
               poderes_de(u.id) AS poderes,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 0) AS canais,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 1) AS escreve,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 2) AS gerencia,
               ARRAY(SELECT categoria_id FROM g WHERE nivel > 0) AS categorias,
               ARRAY(SELECT categoria_id FROM g WHERE nivel > 2) AS gerencia_grupos,
               ARRAY(SELECT segredos_de($1)) AS segredos
             FROM usuarios u WHERE u.id = $1",
        )
        .bind(usuario)
        .fetch_one(conexao)
        .await?;
        Ok(visao)
    }

    pub fn pode(&self, poder: &str) -> bool {
        self.poderes.iter().any(|p| p == poder)
    }

    pub fn exigir(&self, poder: &str) -> Result<(), Erro> {
        self.pode(poder).then_some(()).ok_or(Erro::Proibido)
    }

    /// Canal que a pessoa não vê é 404, igual a inexistente; o que só vê é 403.
    pub fn exigir_escrita(&self, canal: i64) -> Result<(), Erro> {
        if !self.canais.contains(&canal) {
            return Err(Erro::NaoEncontrado);
        }
        self.escreve
            .contains(&canal)
            .then_some(())
            .ok_or(Erro::Proibido)
    }

    /// 404, igual a inexistente, se o documento não está num canal visível. Devolve o canal.
    pub async fn documento(&self, estado: &Estado, id: i64) -> Result<i64, Erro> {
        sqlx::query_scalar("SELECT canal_id FROM documentos WHERE id = $1 AND canal_id = ANY($2)")
            .bind(id)
            .bind(&self.canais)
            .fetch_optional(&estado.cfg.pool)
            .await?
            .ok_or(Erro::NaoEncontrado)
    }

    /// Canal em que a pessoa escreve e que aceita informação nova.
    pub async fn canal_para_escrita(&self, estado: &Estado, id: i64) -> Result<(), Erro> {
        self.exigir_escrita(id)?;
        let arquivado: bool = sqlx::query_scalar(
            "SELECT c.arquivado_em IS NOT NULL OR g.arquivada_em IS NOT NULL
             FROM canais c JOIN categorias g ON g.id = c.categoria_id WHERE c.id = $1",
        )
        .bind(id)
        .fetch_one(&estado.cfg.pool)
        .await?;
        if arquivado {
            return Err(Erro::Invalido("canal arquivado"));
        }
        Ok(())
    }
}
