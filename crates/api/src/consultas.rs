//! Leituras sobre a auditoria e os usuários.

use std::sync::Arc;

use axum::{Json, extract::State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    erro::{Consulta, Erro},
    estado::Estado,
    sessao::Autenticado,
};

type Resposta = Result<Json<Value>, Erro>;

#[derive(Deserialize)]
pub struct Pagina {
    antes: Option<i64>,
    limite: Option<i64>,
    acao: Option<String>,
}

/// `proximo` é o `antes` da página seguinte; nulo quando acabou.
fn pagina(itens: Value, limite: i64) -> Json<Value> {
    let lista = itens.as_array().map(Vec::as_slice).unwrap_or_default();
    let proximo = lista
        .last()
        .filter(|_| lista.len() as i64 == limite)
        .map(|i| i["seq"].clone());
    Json(json!({ "itens": itens, "proximo": proximo }))
}

pub async fn feed(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Consulta(p): Consulta<Pagina>,
) -> Resposta {
    let limite = p.limite.unwrap_or(50).clamp(1, 100);
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item ORDER BY seq DESC), '[]') FROM (
           SELECT a.seq, jsonb_strip_nulls(jsonb_build_object(
             'seq', a.seq, 'quando', a.quando, 'acao', a.acao,
             'documento_id', r.documento_id, 'numero', r.numero, 'titulo', r.titulo, 'resumo', r.resumo,
             'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos,
             'segredo_id', s.id, 'rotulo', s.rotulo,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo))) AS item
           FROM auditoria a
           LEFT JOIN usuarios u ON u.id = a.ator_id
           LEFT JOIN revisoes r
             ON r.documento_id = substring(a.objeto FROM '^documento:([0-9]{1,18})$')::bigint
            AND r.numero::text = a.detalhes ->> 'numero'
           LEFT JOIN segredos s ON a.objeto = 'segredo:' || s.id
           WHERE a.acao IN ('documento.criado', 'documento.editado', 'documento.restaurado',
                            'segredo.criado', 'segredo.trocado')
             AND ($1::bigint IS NULL OR a.seq < $1)
           ORDER BY a.seq DESC
           LIMIT $2) t",
    )
    .bind(p.antes)
    .bind(limite)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(pagina(itens, limite))
}

pub async fn auditoria(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Consulta(p): Consulta<Pagina>,
) -> Resposta {
    if !eu.sessao.admin(&estado) {
        return Err(Erro::Proibido);
    }
    let limite = p.limite.unwrap_or(50).clamp(1, 200);
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item ORDER BY seq DESC), '[]') FROM (
           SELECT a.seq, jsonb_build_object(
             'seq', a.seq, 'quando', a.quando, 'acao', a.acao, 'objeto', a.objeto, 'detalhes', a.detalhes,
             'ator', CASE WHEN u.id IS NOT NULL
                     THEN jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo) END) AS item
           FROM auditoria a LEFT JOIN usuarios u ON u.id = a.ator_id
           WHERE ($1::bigint IS NULL OR a.seq < $1) AND ($2::text IS NULL OR a.acao = $2)
           ORDER BY a.seq DESC
           LIMIT $3) t",
    )
    .bind(p.antes)
    .bind(p.acao)
    .bind(limite)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(pagina(itens, limite))
}

pub async fn usuarios(State(estado): State<Arc<Estado>>, eu: Autenticado) -> Resposta {
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(
            jsonb_build_object('id', u.id, 'nome', u.nome, 'login', u.login, 'ativo', u.ativo,
                               'desativado_em', u.desativado_em)
            || CASE WHEN $1 AND NOT u.ativo THEN jsonb_build_object('segredos_revelados', (
                 SELECT coalesce(jsonb_agg(DISTINCT jsonb_build_object('id', s.id, 'rotulo', s.rotulo)), '[]')
                 FROM auditoria a JOIN segredos s ON a.objeto = 'segredo:' || s.id
                 WHERE a.acao = 'segredo.revelado' AND a.ator_id = u.id))
               ELSE '{}' END
            ORDER BY u.nome), '[]')
         FROM usuarios u",
    )
    .bind(eu.sessao.admin(&estado))
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}
