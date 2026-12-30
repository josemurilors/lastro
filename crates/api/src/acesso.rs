//! Quem vê o quê, num lugar só. Toda consulta que devolve conteúdo filtra pelo que sai daqui.

use crate::{erro::Erro, estado::Estado, sessao::Sessao};

/// Canais, categorias e grupos que uma sessão alcança. Só `Visao::de` constrói.
pub struct Visao {
    /// A conta local, de emergência, vê tudo.
    pub tudo: bool,
    /// Grupos da sessão, em minúsculas.
    pub grupos: Vec<String>,
    pub canais: Vec<i64>,
    pub categorias: Vec<i64>,
}

impl Visao {
    pub async fn de(estado: &Estado, sessao: &Sessao) -> Result<Visao, Erro> {
        let tudo = sessao.guid.is_none();
        // O espaço IA é dos administradores, e a regra mora só aqui: tudo mais sai destes ids.
        let ia = sessao.admin(estado);
        let grupos: Vec<String> = sessao.grupos.iter().map(|g| g.to_lowercase()).collect();
        let categorias: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM categorias
             WHERE CASE espaco WHEN 'ia' THEN $3
                   ELSE $1 OR grupo_leitura IS NULL OR lower(grupo_leitura) = ANY($2) END",
        )
        .bind(tudo)
        .bind(&grupos)
        .bind(ia)
        .fetch_all(&estado.cfg.pool)
        .await?;
        // O canal só restringe mais: passa pela categoria e pelo canal.
        let canais: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM canais WHERE categoria_id = ANY($3)
             AND ($1 OR grupo_leitura IS NULL OR lower(grupo_leitura) = ANY($2))",
        )
        .bind(tudo)
        .bind(&grupos)
        .bind(&categorias)
        .fetch_all(&estado.cfg.pool)
        .await?;
        Ok(Visao {
            tudo,
            grupos,
            canais,
            categorias,
        })
    }

    /// 404, igual a inexistente, se o documento não está num canal visível.
    pub async fn documento(&self, estado: &Estado, id: i64) -> Result<(), Erro> {
        let ve: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM documentos WHERE id = $1 AND canal_id = ANY($2))",
        )
        .bind(id)
        .bind(&self.canais)
        .fetch_one(&estado.cfg.pool)
        .await?;
        ve.then_some(()).ok_or(Erro::NaoEncontrado)
    }

    /// Canal visível que aceita informação nova. Devolve o grupo que vale para os segredos dele:
    /// no espaço IA com diretório, o de administradores.
    pub async fn canal_para_escrita(
        &self,
        estado: &Estado,
        id: i64,
    ) -> Result<Option<String>, Erro> {
        let linha: Option<bool> = sqlx::query_scalar(
            "SELECT c.arquivado_em IS NOT NULL OR g.arquivada_em IS NOT NULL
             FROM canais c JOIN categorias g ON g.id = c.categoria_id
             WHERE c.id = $1 AND c.id = ANY($2)",
        )
        .bind(id)
        .bind(&self.canais)
        .fetch_optional(&estado.cfg.pool)
        .await?;
        match linha.ok_or(Erro::NaoEncontrado)? {
            true => Err(Erro::Invalido("canal arquivado")),
            false => grupo_dos_segredos_de(estado, id).await,
        }
    }
}

/// Grupo que vale para uma senha nascida no canal: o dele ou o do grupo de canais; no espaço IA
/// com diretório, o de administradores. `None`: canal aberto, a pessoa escolhe. Não confere se
/// quem pede enxerga o canal.
pub async fn grupo_dos_segredos_de(estado: &Estado, canal: i64) -> Result<Option<String>, Erro> {
    let cfg = &estado.cfg;
    let da_ia =
        (cfg.diretorio.is_some() && !cfg.grupo_admin.is_empty()).then_some(&cfg.grupo_admin);
    let grupo = sqlx::query_scalar(
        "SELECT CASE g.espaco WHEN 'ia' THEN $2 ELSE coalesce(c.grupo_leitura, g.grupo_leitura) END
         FROM canais c JOIN categorias g ON g.id = c.categoria_id WHERE c.id = $1",
    )
    .bind(canal)
    .bind(da_ia)
    .fetch_one(&cfg.pool)
    .await?;
    Ok(grupo)
}
