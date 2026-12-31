//! Leituras sobre a auditoria e os usuários.

use std::sync::Arc;

use axum::{Json, extract::State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Consulta, Erro},
    estado::Estado,
    sessao::Autenticado,
};

type Resposta = Result<Json<Value>, Erro>;

#[derive(Deserialize)]
pub struct Pagina {
    antes: Option<i64>,
    limite: Option<i64>,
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
    eu: Autenticado,
    Consulta(p): Consulta<Pagina>,
) -> Resposta {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let limite = p.limite.unwrap_or(50).clamp(1, 100);
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item ORDER BY seq DESC), '[]') FROM (
           SELECT a.seq, jsonb_strip_nulls(jsonb_build_object(
             'seq', a.seq, 'quando', a.quando, 'acao', a.acao,
             'documento_id', r.documento_id, 'canal_id', d.canal_id, 'numero', r.numero, 'titulo', r.titulo, 'resumo', r.resumo,
             'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos,
             'segredo_id', s.id, 'rotulo', s.rotulo,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia))) AS item
           FROM auditoria a
           LEFT JOIN usuarios u ON u.id = a.ator_id
           LEFT JOIN revisoes r
             ON r.documento_id = substring(a.objeto FROM '^documento:([0-9]{1,18})$')::bigint
            AND r.numero::text = a.detalhes ->> 'numero'
           LEFT JOIN documentos d ON d.id = r.documento_id
           LEFT JOIN segredos s ON a.objeto = 'segredo:' || s.id AND s.id = ANY($3)
           WHERE (d.canal_id = ANY($4) OR s.id IS NOT NULL) AND a.acao IN ('documento.criado', 'documento.editado', 'documento.restaurado',
                            'segredo.criado', 'segredo.trocado')
             AND ($1::bigint IS NULL OR a.seq < $1)
           ORDER BY a.seq DESC
           LIMIT $2) t",
    )
    .bind(p.antes)
    .bind(limite)
    .bind(&v.segredos)
    .bind(&v.canais)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(pagina(itens, limite))
}
