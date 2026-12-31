//! O que as telas mostram sem ninguém pedir, e a consulta de grupo do AD antes de vinculá-lo.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
};
use serde_json::{Value, json};

use crate::{acesso::Visao, erro::Erro, estado::Estado, sessao::Autenticado};

/// Entradas da emergência (para Administradores) e gente nova revelando senha minha, dos últimos
/// 30 dias. `sem_administrador_local` só é verdadeiro para quem pode resolver.
pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item ORDER BY seq DESC), '[]') FROM (
           SELECT a.seq, jsonb_build_object('seq', a.seq, 'quando', a.quando, 'texto',
             CASE a.acao
               WHEN 'sessao.local' THEN 'A conta de emergência entrou no sistema.'
               WHEN 'segredo.novo_revelador' THEN 'Mais gente passou a revelar a senha ' || s.rotulo || '.'
               ELSE coalesce(u.nome, 'Alguém') || ' mudou quem revela a senha ' || s.rotulo || '.'
             END) AS item
           FROM auditoria a
           LEFT JOIN usuarios u ON u.id = a.ator_id
           LEFT JOIN segredos s ON a.objeto = 'segredo:' || s.id
           WHERE a.quando > now() - interval '30 days' AND a.ator_id IS DISTINCT FROM $1
             AND NOT canal_apagado(s.canal_id)
             AND (($2 AND a.acao = 'sessao.local' AND a.detalhes ->> 'alerta' = 'true')
               OR (a.acao IN ('segredo.novo_revelador', 'segredo.reveladores') AND s.responsavel_id = $1))
           ORDER BY a.seq DESC LIMIT 10) t",
    )
    .bind(v.usuario)
    .bind(v.administrador && !v.emergencia)
    .fetch_one(&estado.cfg.pool)
    .await?;
    let sem_local = v.administrador
        && sqlx::query_scalar::<_, i64>(crate::fila::ADMINISTRADORES)
            .fetch_one(&estado.cfg.pool)
            .await?
            == 0;
    Ok(Json(
        json!({ "itens": itens, "sem_administrador_local": sem_local }),
    ))
}

/// Onde está no diretório o grupo com esse nome, para o Administrador conferir antes de vincular.
pub async fn grupo_do_ad(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(nome): Path<String>,
) -> Result<Json<Value>, Erro> {
    if !Visao::de(&estado, &eu.sessao).await?.administrador {
        return Err(Erro::Proibido);
    }
    let Some(diretorio) = &estado.cfg.diretorio else {
        return Err(Erro::NaoEncontrado);
    };
    let grupo = diretorio
        .grupo(&nome)
        .await
        .map_err(|_| Erro::Indisponivel("AD fora do ar"))?
        .ok_or(Erro::NaoEncontrado)?;
    Ok(Json(json!({ "local": grupo.local })))
}
