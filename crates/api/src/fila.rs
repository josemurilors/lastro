//! Mudanças de permissão em fila única no banco: quem pede é conferido de novo, grava e audita na
//! mesma transação, e as travas (último Administrador local, alguém que gerencie) valem no fim.

use serde_json::Value;
use sqlx::{PgConnection, Postgres, Transaction};

use crate::{acesso::Visao, erro::Erro, estado::Estado, sessao::Autenticado};

/// Administradores locais, diretos e com senha definitiva: o que não pode zerar.
pub const ADMINISTRADORES: &str = "SELECT count(DISTINCT u.id) FROM usuarios u
    JOIN atribuicoes t ON t.usuario_id = u.id JOIN papeis p ON p.id = t.papel_id AND p.admin
    JOIN senhas_contas s ON s.usuario_id = u.id AND s.vence_em IS NULL
    WHERE u.tipo = 'local' AND NOT u.emergencia AND u.ativo";

/// Grupos do espaço Humanos e canais com lista própria sem ninguém ativo que gerencie.
const SEM_GERENTE: &str = "WITH p AS (SELECT id FROM usuarios WHERE ativo AND NOT emergencia)
    , com_grupo AS MATERIALIZED (
      SELECT DISTINCT categoria_id FROM grupos_dos(ARRAY(SELECT id FROM p)) WHERE nivel = 3),
    com_canal AS MATERIALIZED (
      SELECT DISTINCT canal_id FROM canais_dos(ARRAY(SELECT id FROM p)) WHERE nivel = 3)
    SELECT 'categoria:' || g.id FROM categorias g
    WHERE g.espaco = 'humano' AND g.arquivada_em IS NULL AND g.apagada_em IS NULL
      AND g.pai_id IS NULL AND NOT EXISTS (
      SELECT FROM com_grupo n WHERE n.categoria_id = g.id)
    UNION ALL SELECT 'canal:' || x.id FROM canais x
    WHERE x.lista_propria AND x.arquivado_em IS NULL AND NOT canal_apagado(x.id) AND NOT EXISTS (
      SELECT FROM com_canal n WHERE n.canal_id = x.id)";

pub struct Mudanca {
    pub tx: Transaction<'static, Postgres>,
    /// Quem pede, já dentro da fila.
    pub ator: Visao,
    /// Só a emergência e a desativação de conta podem deixar algo sem gerente.
    pub dispensa_gerente: bool,
    pub(crate) listas_ia: Vec<(i64, String)>,
    administradores: i64,
    sem_gerente: Vec<String>,
}

impl Mudanca {
    /// Entra na fila. Só confere quem pede e a fotografia das travas; o poder é de quem chama.
    pub async fn abrir(estado: &Estado, eu: &Autenticado) -> Result<Mudanca, Erro> {
        let mut tx = estado.cfg.pool.begin().await?;
        exclusiva(&mut tx).await?;
        let ator = Visao::ler(&mut tx, &eu.sessao).await?;
        definir_ator(&mut tx, ator.usuario).await?;
        let administradores = sqlx::query_scalar(ADMINISTRADORES)
            .fetch_one(&mut *tx)
            .await?;
        let sem_gerente = sqlx::query_scalar(SEM_GERENTE).fetch_all(&mut *tx).await?;
        Ok(Mudanca {
            tx,
            dispensa_gerente: ator.emergencia,
            ator,
            listas_ia: Vec::new(),
            administradores,
            sem_gerente,
        })
    }

    /// `abrir` para mudar permissão: acesso, equipes, quem revela e mover entre canais.
    pub async fn permissao(estado: &Estado, eu: &Autenticado) -> Result<Mudanca, Erro> {
        let mut m = Mudanca::abrir(estado, eu).await?;
        m.exigir_ad().await?;
        Ok(m)
    }

    /// Pessoa do AD sem conferência em dia lê e escreve, mas não muda permissão.
    pub async fn exigir_ad(&mut self) -> Result<(), Erro> {
        exigir_ad(&mut self.tx, self.ator.usuario).await
    }

    /// Recusa o que deixaria o sistema sem Administrador local ou um grupo sem gerente, audita e
    /// grava. Sem gerente, quem resolve é a emergência.
    pub async fn fechar(mut self, acao: &str, objeto: String, detalhes: Value) -> Result<(), Erro> {
        self.conferir_travas().await?;
        auditar(&mut self.tx, self.ator.usuario, acao, &objeto, detalhes).await?;
        self.tx.commit().await?;
        Ok(())
    }

    pub async fn conferir_travas(&mut self) -> Result<(), Erro> {
        let administradores: i64 = sqlx::query_scalar(ADMINISTRADORES)
            .fetch_one(&mut *self.tx)
            .await?;
        if self.administradores > 0 && administradores == 0 {
            return Err(Erro::Invalido(
                "é o último Administrador local; dê o papel a outra conta local antes",
            ));
        }
        if self.dispensa_gerente {
            return Ok(());
        }
        let depois: Vec<String> = sqlx::query_scalar(SEM_GERENTE)
            .fetch_all(&mut *self.tx)
            .await?;
        if depois.iter().any(|d| !self.sem_gerente.contains(d)) {
            return Err(Erro::Invalido(
                "ficaria sem ninguém que gerencie; dê Gerenciar a alguém antes",
            ));
        }
        Ok(())
    }
}

// Ordem das travas, em todo caminho que grava: primeiro a fila (`permissoes`), depois linhas, e a
// cadeia da auditoria por último. Quem muda permissão entra exclusivo (`Mudanca`); quem grava
// documento, segredo ou pessoa entra compartilhado. Linha antes da fila fecha um ciclo com quem já
// tem a fila e quer a linha.

/// Fila compartilhada de quem grava documento, segredo ou pessoa: mudança de permissão espera, e a
/// permissão lida depois disto vale até o fim da transação. Entre antes de travar qualquer linha.
pub async fn entre_mudancas(conexao: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtext('permissoes'))")
        .execute(conexao)
        .await?;
    Ok(())
}

/// Trava exclusiva, antes de travar linhas que podem revogar tokens.
pub async fn exclusiva(conexao: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('permissoes'))")
        .execute(conexao)
        .await?;
    Ok(())
}

/// Identifica o autor para os gatilhos da transação.
pub async fn definir_ator(conexao: &mut PgConnection, ator: i64) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT definir_ator_auditoria($1)")
        .bind(ator)
        .execute(conexao)
        .await?;
    Ok(())
}

/// `definir_usuario_ativo` pela fila, para quem está fora de uma `Mudanca`.
pub async fn definir_ativo(
    pool: &sqlx::PgPool,
    usuario: i64,
    ativo: bool,
    motivo: &str,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    exclusiva(&mut tx).await?;
    sqlx::query("SELECT definir_usuario_ativo($1, $2, $3)")
        .bind(usuario)
        .bind(ativo)
        .bind(motivo)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

pub async fn exigir_ad(conexao: &mut PgConnection, usuario: i64) -> Result<(), Erro> {
    let em_dia: bool = sqlx::query_scalar("SELECT ad_fresco(u) FROM usuarios u WHERE u.id = $1")
        .bind(usuario)
        .fetch_one(conexao)
        .await?;
    em_dia.then_some(()).ok_or(Erro::Indisponivel(
        "sem conferência no AD há mais de 60 minutos: mudar permissão fica suspenso",
    ))
}

pub async fn auditar(
    conexao: &mut PgConnection,
    ator: i64,
    acao: &str,
    objeto: &str,
    detalhes: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT auditar($1, $2, $3, $4)")
        .bind(ator)
        .bind(acao)
        .bind(objeto)
        .bind(detalhes)
        .execute(conexao)
        .await?;
    Ok(())
}
