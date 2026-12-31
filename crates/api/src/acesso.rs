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
    /// Identidade de IA.
    pub agente: bool,
    canais_ia: Vec<i64>,
    categorias_ia: Vec<i64>,
}

impl Visao {
    pub async fn de(estado: &Estado, sessao: &Sessao) -> Result<Visao, Erro> {
        let mut conexao = estado.cfg.pool.acquire().await?;
        Self::ler(&mut conexao, sessao).await
    }

    /// Lê pela conexão dada: dentro de uma transação, vale o que ela já gravou.
    pub async fn ler(conexao: &mut PgConnection, sessao: &Sessao) -> Result<Visao, Erro> {
        let mut visao: Visao = sqlx::query_as(
            "WITH c AS MATERIALIZED (SELECT * FROM niveis_de_canal($1)),
                  g AS MATERIALIZED (SELECT * FROM niveis_de_grupo($1))
             SELECT u.id AS usuario, u.emergencia, administrador(u.id) AS administrador,
               poderes_de(u.id) AS poderes,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 0) AS canais,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 1) AS escreve,
               ARRAY(SELECT canal_id FROM c WHERE nivel > 2) AS gerencia,
               ARRAY(SELECT categoria_id FROM g WHERE nivel > 0) AS categorias,
               ARRAY(SELECT categoria_id FROM g WHERE nivel > 2) AS gerencia_grupos,
               ARRAY(SELECT segredos_de($1)) AS segredos, u.ia AS agente,
               ARRAY(SELECT k.id FROM canais k JOIN categorias x ON x.id = k.categoria_id
                     WHERE x.espaco = 'ia') AS canais_ia,
               ARRAY(SELECT id FROM categorias WHERE espaco = 'ia') AS categorias_ia
             FROM usuarios u WHERE u.id = $1 AND ($2::bigint IS NULL OR token_vigente($2, u.id))",
        )
        .bind(sessao.usuario)
        .bind(sessao.token_id)
        .fetch_optional(conexao)
        .await?
        .ok_or(Erro::NaoAutenticado)?;
        if let Some(escopos) = &sessao.escopos {
            visao.limitar(escopos);
        }
        Ok(visao)
    }

    /// Token de pessoa: o menor entre o escopo e o que ela pode agora. Nunca gerencia, não tem
    /// poder nem segredo. Escrever inclui ler.
    fn limitar(&mut self, escopos: &[String]) {
        let tem = |ia: bool, verbo: &str| {
            let espaco = if ia { "ia" } else { "humanos" };
            escopos.iter().any(|e| *e == format!("{espaco}:{verbo}"))
        };
        let le = |ia| tem(ia, "ler") || tem(ia, "escrever");
        let (canais_ia, categorias_ia) = (&self.canais_ia, &self.categorias_ia);
        self.canais.retain(|c| le(canais_ia.contains(c)));
        self.escreve
            .retain(|c| tem(canais_ia.contains(c), "escrever"));
        self.categorias.retain(|c| le(categorias_ia.contains(c)));
        self.gerencia.clear();
        self.gerencia_grupos.clear();
        self.poderes.clear();
        self.segredos.clear();
        self.administrador = false;
        self.emergencia = false;
    }

    /// A IA só arquiva (ou reativa) o que ela criou, e nada que leve junto coisa de outra conta.
    /// `alheio` é um `SELECT EXISTS` com o alvo em `$1` e quem pede em `$2`.
    pub async fn so_o_que_criou(
        &self,
        conexao: &mut PgConnection,
        alheio: &'static str,
        alvo: i64,
    ) -> Result<(), Erro> {
        if !self.agente {
            return Ok(());
        }
        let de_outro: bool = sqlx::query_scalar(alheio)
            .bind(alvo)
            .bind(self.usuario)
            .fetch_one(conexao)
            .await?;
        (!de_outro).then_some(()).ok_or(Erro::Proibido)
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
        exigir_ativo(&mut *estado.cfg.pool.acquire().await?, id).await
    }
}

/// Recusa canal arquivado ou em grupo arquivado. Repita na transação que grava.
pub async fn exigir_ativo(conexao: &mut PgConnection, canal: i64) -> Result<(), Erro> {
    let arquivado: bool = sqlx::query_scalar(
        "SELECT c.arquivado_em IS NOT NULL OR g.arquivada_em IS NOT NULL
         FROM canais c JOIN categorias g ON g.id = c.categoria_id WHERE c.id = $1",
    )
    .bind(canal)
    .fetch_one(conexao)
    .await?;
    if arquivado {
        return Err(Erro::Invalido("canal arquivado"));
    }
    Ok(())
}
