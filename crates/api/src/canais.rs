//! Grupos de canais (`categorias`) e canais. Mudar exige ser administrador e enxergar o alvo.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{
    acesso::Visao,
    erro::{Consulta, Corpo, Erro, codigo},
    estado::Estado,
    sessao::Autenticado,
};

/// `grupo_leitura` tem de vir no pedido, nem que seja `null`: esquecer não abre um canal.
fn explicito<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(d)
}

pub(crate) fn validar(nome: &str, grupo: Option<&str>) -> Result<(), Erro> {
    if nome.trim().is_empty() || nome.len() > 100 {
        return Err(Erro::Invalido("nome vazio ou longo demais"));
    }
    if grupo.is_some_and(|g| g.trim().is_empty() || g.len() > 200) {
        return Err(Erro::Invalido("quem vê: informe o grupo ou deixe nulo"));
    }
    Ok(())
}

fn repetido(e: sqlx::Error) -> Erro {
    if codigo(&e).as_deref() == Some("23505") {
        return Erro::Invalido("já existe com esse nome");
    }
    e.into()
}

async fn espaco_de(estado: &Estado, categoria: i64) -> Result<String, Erro> {
    let espaco = sqlx::query_scalar("SELECT espaco FROM categorias WHERE id = $1")
        .bind(categoria)
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(espaco)
}

/// No espaço IA quem vê são os administradores; o banco também recusa.
fn sem_quem_ve(espaco: &str, grupo: Option<&str>) -> Result<(), Erro> {
    if espaco == "ia" && grupo.is_some() {
        return Err(Erro::Invalido("o espaço IA não tem quem vê"));
    }
    Ok(())
}

async fn visao_de_admin(estado: &Estado, eu: &Autenticado) -> Result<Visao, Erro> {
    if !eu.sessao.admin(estado) {
        return Err(Erro::Proibido);
    }
    Visao::de(estado, &eu.sessao).await
}

async fn auditar(
    conexao: &mut PgConnection,
    ator: i64,
    acao: &str,
    objeto: String,
    detalhes: Value,
) -> Result<(), Erro> {
    sqlx::query("SELECT auditar($1, $2, $3, $4)")
        .bind(ator)
        .bind(acao)
        .bind(objeto)
        .bind(detalhes)
        .execute(conexao)
        .await?;
    Ok(())
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let categorias: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
            'id', g.id, 'nome', g.nome, 'espaco', g.espaco, 'ordem', g.ordem, 'grupo_leitura', g.grupo_leitura,
            'arquivada_em', g.arquivada_em,
            'canais', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                'id', c.id, 'nome', c.nome, 'ordem', c.ordem,
                'grupo_leitura', c.grupo_leitura, 'arquivado_em', c.arquivado_em,
                'restrito', coalesce(c.grupo_leitura, g.grupo_leitura) IS NOT NULL,
                'informacoes', (SELECT count(*) FROM documentos d WHERE d.canal_id = c.id))
                ORDER BY c.ordem, lower(c.nome)), '[]')
              FROM canais c WHERE c.categoria_id = g.id AND c.id = ANY($2)))
            ORDER BY g.ordem, lower(g.nome)), '[]')
         FROM categorias g WHERE g.id = ANY($1)",
    )
    .bind(&v.categorias)
    .bind(&v.canais)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "categorias": categorias })))
}

#[derive(Deserialize)]
pub struct Categoria {
    nome: String,
    /// `humano` (padrão) ou `ia`. Não muda depois de criado.
    espaco: Option<String>,
    #[serde(default)]
    ordem: i32,
    #[serde(deserialize_with = "explicito")]
    grupo_leitura: Option<String>,
    #[serde(default)]
    arquivada: bool,
}

/// Grava o grupo e o evento de auditoria na transação dada; quem chama já conferiu tudo.
pub(crate) async fn inserir_categoria(
    conexao: &mut PgConnection,
    nome: &str,
    ordem: i32,
    grupo: Option<&str>,
    autor: i64,
    espaco: &str,
) -> Result<i64, Erro> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO categorias (nome, ordem, grupo_leitura, criado_por, espaco)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(nome)
    .bind(ordem)
    .bind(grupo)
    .bind(autor)
    .bind(espaco)
    .fetch_one(&mut *conexao)
    .await
    .map_err(repetido)?;
    let detalhes = json!({ "nome": nome, "grupo_leitura": grupo, "espaco": espaco });
    let objeto = format!("categoria:{id}");
    auditar(conexao, autor, "categoria.criada", objeto, detalhes).await?;
    Ok(id)
}

/// Como `inserir_categoria`, para um canal.
pub(crate) async fn inserir_canal(
    conexao: &mut PgConnection,
    categoria: i64,
    nome: &str,
    grupo: Option<&str>,
    ordem: i32,
    autor: i64,
) -> Result<i64, Erro> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO canais (categoria_id, nome, grupo_leitura, ordem, criado_por)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(categoria)
    .bind(nome)
    .bind(grupo)
    .bind(ordem)
    .bind(autor)
    .fetch_one(&mut *conexao)
    .await
    .map_err(repetido)?;
    let detalhes = json!({ "nome": nome, "grupo_leitura": grupo, "categoria": categoria });
    auditar(
        conexao,
        autor,
        "canal.criado",
        format!("canal:{id}"),
        detalhes,
    )
    .await?;
    Ok(id)
}

pub async fn criar_categoria(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(c): Corpo<Categoria>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    visao_de_admin(&estado, &eu).await?;
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let espaco = c.espaco.as_deref().unwrap_or("humano");
    if !["humano", "ia"].contains(&espaco) {
        return Err(Erro::Invalido("espaço desconhecido"));
    }
    sem_quem_ve(espaco, c.grupo_leitura.as_deref())?;
    let mut tx = estado.cfg.pool.begin().await?;
    let autor = eu.sessao.usuario;
    let grupo = c.grupo_leitura.as_deref();
    let id = inserir_categoria(&mut tx, &c.nome, c.ordem, grupo, autor, espaco).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

pub async fn alterar_categoria(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(c): Corpo<Categoria>,
) -> Result<StatusCode, Erro> {
    let v = visao_de_admin(&estado, &eu).await?;
    if !v.categorias.contains(&id) {
        return Err(Erro::NaoEncontrado);
    }
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let espaco = espaco_de(&estado, id).await?;
    if c.espaco.as_ref().is_some_and(|novo| *novo != espaco) {
        return Err(Erro::Invalido("o espaço de um grupo não muda"));
    }
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query(
        "UPDATE categorias SET nome = $2, ordem = $3, grupo_leitura = $4,
             arquivada_em = CASE WHEN $5 THEN coalesce(arquivada_em, now()) END
         WHERE id = $1",
    )
    .bind(id)
    .bind(&c.nome)
    .bind(c.ordem)
    .bind(&c.grupo_leitura)
    .bind(c.arquivada)
    .execute(&mut *tx)
    .await
    .map_err(repetido)?;
    let detalhes =
        json!({ "nome": c.nome, "grupo_leitura": c.grupo_leitura, "arquivada": c.arquivada });
    auditar(
        &mut tx,
        eu.sessao.usuario,
        "categoria.alterada",
        format!("categoria:{id}"),
        detalhes,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct NovoCanal {
    categoria_id: i64,
    nome: String,
    #[serde(default)]
    ordem: i32,
    #[serde(deserialize_with = "explicito")]
    grupo_leitura: Option<String>,
}

pub async fn criar_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(c): Corpo<NovoCanal>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let v = visao_de_admin(&estado, &eu).await?;
    if !v.categorias.contains(&c.categoria_id) {
        return Err(Erro::NaoEncontrado);
    }
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let espaco = espaco_de(&estado, c.categoria_id).await?;
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    let mut tx = estado.cfg.pool.begin().await?;
    let autor = eu.sessao.usuario;
    let grupo = c.grupo_leitura.as_deref();
    let id = inserir_canal(&mut tx, c.categoria_id, &c.nome, grupo, c.ordem, autor).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
pub struct Canal {
    categoria_id: i64,
    nome: String,
    #[serde(default)]
    ordem: i32,
    #[serde(deserialize_with = "explicito")]
    grupo_leitura: Option<String>,
    #[serde(default)]
    arquivado: bool,
}

pub async fn alterar_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(c): Corpo<Canal>,
) -> Result<StatusCode, Erro> {
    let v = visao_de_admin(&estado, &eu).await?;
    if !v.canais.contains(&id) || !v.categorias.contains(&c.categoria_id) {
        return Err(Erro::NaoEncontrado);
    }
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let de: i64 = sqlx::query_scalar("SELECT categoria_id FROM canais WHERE id = $1")
        .bind(id)
        .fetch_one(&estado.cfg.pool)
        .await?;
    let espaco = espaco_de(&estado, c.categoria_id).await?;
    if espaco_de(&estado, de).await? != espaco {
        return Err(Erro::Invalido("canal não muda de espaço"));
    }
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query(
        "UPDATE canais SET categoria_id = $2, nome = $3, ordem = $4, grupo_leitura = $5,
             arquivado_em = CASE WHEN $6 THEN coalesce(arquivado_em, now()) END
         WHERE id = $1",
    )
    .bind(id)
    .bind(c.categoria_id)
    .bind(&c.nome)
    .bind(c.ordem)
    .bind(&c.grupo_leitura)
    .bind(c.arquivado)
    .execute(&mut *tx)
    .await
    .map_err(repetido)?;
    let detalhes = json!({ "nome": c.nome, "grupo_leitura": c.grupo_leitura,
                           "categoria": c.categoria_id, "arquivado": c.arquivado });
    auditar(
        &mut tx,
        eu.sessao.usuario,
        "canal.alterado",
        format!("canal:{id}"),
        detalhes,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Pagina {
    antes: Option<i64>,
    limite: Option<i64>,
}

/// Informações do canal em ordem de criação, a mais nova por último. `antes` busca as anteriores.
pub async fn informacoes(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Consulta(p): Consulta<Pagina>,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    if !v.canais.contains(&id) {
        return Err(Erro::NaoEncontrado);
    }
    let limite = p.limite.unwrap_or(50).clamp(1, 100);
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item ORDER BY id), '[]') FROM (
           SELECT d.id, jsonb_build_object(
             'id', d.id, 'tipo', d.tipo, 'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo,
             'criado_em', d.criado_em, 'atualizado_em', r.criada_em,
             'autor', jsonb_build_object('nome', c.nome, 'login', c.login, 'ativo', c.ativo),
             'editor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo)) AS item
           FROM documentos d
           JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
           JOIN usuarios u ON u.id = r.autor_id
           JOIN usuarios c ON c.id = d.criado_por
           WHERE d.canal_id = $1 AND d.arquivado_em IS NULL AND ($2::bigint IS NULL OR d.id < $2)
           ORDER BY d.id DESC
           LIMIT $3) t",
    )
    .bind(id)
    .bind(p.antes)
    .bind(limite)
    .fetch_one(&estado.cfg.pool)
    .await?;
    let mais = itens.as_array().is_some_and(|l| l.len() as i64 == limite);
    Ok(Json(json!({ "itens": itens, "mais": mais })))
}
