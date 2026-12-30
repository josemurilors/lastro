//! Cofre: o banco guarda rótulo e impressões; o valor só existe no OpenBao.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use lastro_core::sanitizador;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    documentos::sanitizar,
    erro::{Corpo, Erro},
    estado::Estado,
    sessao::Autenticado,
};

fn validar_valor(valor: &str) -> Result<(), Erro> {
    if valor.is_empty() || valor.len() > 10_000 {
        return Err(Erro::Invalido("valor vazio ou longo demais"));
    }
    Ok(())
}

/// Documentos e revisões, antigas inclusive, que já têm a senha escrita. O filtro só barra o que
/// vier depois; estas precisam de atenção. Não devolve texto algum, para não repetir a senha.
async fn encontrada_em(estado: &Estado, valor: &str) -> Result<Value, Erro> {
    // shortcut: lê todo o histórico a cada cadastro; indexar quando passar de dezenas de MB.
    let linhas: Vec<(i64, i32, String)> = sqlx::query_as(
        "SELECT documento_id, numero, concat_ws(E'\\n', titulo, conteudo, resumo)
         FROM revisoes WHERE expurgada_em IS NULL ORDER BY documento_id, numero",
    )
    .fetch_all(&estado.cfg.pool)
    .await?;
    let valor = valor.to_string();
    let achadas = tokio::task::spawn_blocking(move || {
        let mut achadas: BTreeMap<i64, Vec<i32>> = BTreeMap::new();
        for (documento, numero, _) in linhas
            .iter()
            .filter(|(_, _, texto)| sanitizador::aparece(&valor, texto))
        {
            achadas.entry(*documento).or_default().push(*numero);
        }
        achadas
    })
    .await
    .map_err(|e| Erro::Interno(e.to_string()))?;
    Ok(achadas
        .into_iter()
        .map(|(documento, numeros)| json!({ "documento_id": documento, "numeros": numeros }))
        .collect())
}

/// Grupo de leitura e caminho no cofre, já conferindo a permissão de quem pede.
async fn permitido(estado: &Estado, eu: &Autenticado, id: &str) -> Result<String, Erro> {
    let linha: Option<(String, String)> =
        sqlx::query_as("SELECT grupo_leitura, caminho_cofre FROM segredos WHERE id = $1")
            .bind(id)
            .fetch_optional(&estado.cfg.pool)
            .await?;
    let (grupo, caminho) = linha.ok_or(Erro::NaoEncontrado)?;
    if !eu.sessao.pertence(&grupo) {
        return Err(Erro::Proibido);
    }
    Ok(caminho)
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    estado.cfg.cofre.disponivel().await?;
    let grupos: Vec<String> = eu.sessao.grupos.iter().map(|g| g.to_lowercase()).collect();
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
            'id', s.id, 'rotulo', s.rotulo, 'tipo', s.tipo, 'grupo_leitura', s.grupo_leitura,
            'trocado_em', s.trocado_em, 'protegida', cardinality(s.impressoes) > 0,
            'pode_revelar', $1 OR lower(s.grupo_leitura) = ANY($2),
            'alterado_por', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo))
            ORDER BY s.rotulo), '[]')
         FROM segredos s JOIN usuarios u ON u.id = s.alterado_por",
    )
    .bind(eu.sessao.guid.is_none())
    .bind(grupos)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

#[derive(Deserialize)]
pub struct Novo {
    rotulo: String,
    tipo: String,
    grupo_leitura: String,
    valor: String,
}

pub async fn criar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<Novo>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    estado.cfg.cofre.disponivel().await?;
    for campo in [&n.rotulo, &n.tipo, &n.grupo_leitura] {
        if campo.trim().is_empty() || campo.len() > 200 {
            return Err(Erro::Invalido(
                "rótulo, tipo ou grupo vazio ou longo demais",
            ));
        }
    }
    validar_valor(&n.valor)?;
    if !eu.sessao.pertence(&n.grupo_leitura) {
        return Err(Erro::Proibido);
    }
    let campos = [
        ("rotulo", &*n.rotulo),
        ("tipo", &*n.tipo),
        ("grupo_leitura", &*n.grupo_leitura),
    ];
    sanitizar(&estado, eu.sessao.usuario, &campos).await?;
    let impressao = sanitizador::impressao(&estado.cfg.chave_hmac, &n.valor);
    if let Some(i) = &impressao
        && sanitizador::candidatas(&estado.cfg.chave_hmac, &format!("{}\n{}", n.rotulo, n.tipo))
            .contains(i)
    {
        return Err(Erro::PareceSenha("rotulo"));
    }

    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|e| Erro::Interno(e.to_string()))?;
    let id = format!("{:08x}", u32::from_le_bytes(bytes));
    // Cofre antes da linha: se o banco falhar sobra um valor órfão, nunca um segredo sem valor.
    estado.cfg.cofre.gravar(&id, &n.valor).await?;
    let protegida = impressao.is_some();
    sqlx::query(
        "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por)
         VALUES ($1, $2, $3, $1, $4, $5, $6, $6)",
    )
    .bind(&id)
    .bind(n.rotulo)
    .bind(n.tipo)
    .bind(n.grupo_leitura)
    .bind(impressao.into_iter().collect::<Vec<_>>())
    .bind(eu.sessao.usuario)
    .execute(&estado.cfg.pool)
    .await?;
    let placeholder = format!("{{{{secret:{id}}}}}");
    let corpo = json!({
        "id": id,
        "placeholder": placeholder,
        "protegida": protegida,
        "encontrada_em": encontrada_em(&estado, &n.valor).await?,
    });
    Ok((StatusCode::CREATED, Json(corpo)))
}

#[derive(Deserialize)]
pub struct Troca {
    valor: String,
}

pub async fn trocar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
    Corpo(t): Corpo<Troca>,
) -> Result<Json<Value>, Erro> {
    estado.cfg.cofre.disponivel().await?;
    validar_valor(&t.valor)?;
    let caminho = permitido(&estado, &eu, &id).await?;
    let impressao = sanitizador::impressao(&estado.cfg.chave_hmac, &t.valor);
    let protegida = impressao.is_some();
    // Impressão antes do cofre: uma falha no meio só deixa uma impressão a mais.
    sqlx::query(
        "UPDATE segredos SET impressoes = impressoes || $2, alterado_por = $3, trocado_em = now() WHERE id = $1",
    )
    .bind(&id)
    .bind(impressao.into_iter().collect::<Vec<_>>())
    .bind(eu.sessao.usuario)
    .execute(&estado.cfg.pool)
    .await?;
    estado.cfg.cofre.gravar(&caminho, &t.valor).await?;
    Ok(Json(
        json!({ "protegida": protegida, "encontrada_em": encontrada_em(&estado, &t.valor).await? }),
    ))
}

pub async fn revelar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<Json<Value>, Erro> {
    estado.cfg.cofre.disponivel().await?;
    let caminho = permitido(&estado, &eu, &id).await?;
    if !eu.sessao.confirmado() {
        return Err(Erro::ConfirmarSenha);
    }
    // Fora de transação: quando a consulta volta, o registro já está gravado.
    sqlx::query("SELECT auditar($1, 'segredo.revelado', 'segredo:' || $2)")
        .bind(eu.sessao.usuario)
        .bind(&id)
        .execute(&estado.cfg.pool)
        .await?;
    let valor = estado.cfg.cofre.ler(&caminho).await?;
    Ok(Json(json!({ "valor": valor })))
}
