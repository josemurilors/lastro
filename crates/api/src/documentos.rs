//! Documentos e revisões. O autor vem sempre da sessão.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use lastro_core::{diff, sanitizador, wikilinks};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{
    erro::{Consulta, Corpo, Erro, codigo},
    estado::Estado,
    sessao::{Autenticado, auditar},
};

type Resposta = Result<Json<Value>, Erro>;

const RECUSAS: usize = 5;
const JANELA: Duration = Duration::from_secs(900);

/// Com `recusar`, registra uma recusa, a não ser que a pessoa já esteja no limite.
/// Devolve se ela estava no limite.
fn no_limite(estado: &Estado, ator: i64, recusar: bool) -> bool {
    let mut mapa = estado.recusas.lock().unwrap();
    let lista = mapa.entry(ator).or_default();
    lista.retain(|t| t.elapsed() < JANELA);
    let cheia = lista.len() >= RECUSAS;
    if recusar && !cheia {
        lista.push(Instant::now());
    }
    cheia
}

/// 422 se algum campo contém uma senha cadastrada. Toda recusa é auditada, e quem acumula 5 em
/// 15 minutos recebe 429, para o filtro não servir de oráculo de senhas.
pub async fn sanitizar(
    estado: &Estado,
    ator: i64,
    campos: &[(&'static str, &str)],
) -> Result<(), Erro> {
    if no_limite(estado, ator, false) {
        return Err(Erro::MuitasTentativas);
    }
    for &(nome, texto) in campos {
        let (chave, texto) = (estado.cfg.chave_hmac.clone(), texto.to_string());
        let candidatas =
            tokio::task::spawn_blocking(move || sanitizador::candidatas(&chave, &texto))
                .await
                .map_err(|e| Erro::Interno(e.to_string()))?;
        if candidatas.is_empty() {
            continue;
        }
        let acha: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT FROM segredos WHERE impressoes && $1)")
                .bind(candidatas)
                .fetch_one(&estado.cfg.pool)
                .await?;
        if acha {
            // Conferir e contar numa trava só: palpites simultâneos não passam do limite.
            if no_limite(estado, ator, true) {
                return Err(Erro::MuitasTentativas);
            }
            // Sem o texto e sem dizer qual segredo.
            auditar(
                estado,
                Some(ator),
                "texto.barrado",
                json!({ "campo": nome }),
            )
            .await?;
            return Err(Erro::PareceSenha(nome));
        }
    }
    // Quem estourou o limite enquanto este pedido era conferido também não aprende nada.
    if no_limite(estado, ator, false) {
        return Err(Erro::MuitasTentativas);
    }
    Ok(())
}

struct Texto {
    titulo: String,
    conteudo: String,
    resumo: String,
}

impl Texto {
    async fn validar(&self, estado: &Estado, autor: i64) -> Result<(), Erro> {
        if self.titulo.trim().is_empty() || self.titulo.len() > 300 {
            return Err(Erro::Invalido("título vazio ou longo demais"));
        }
        // O índice de busca do Postgres não passa de 1 MB.
        if self.conteudo.len() > 500_000 || self.resumo.len() > 1000 {
            return Err(Erro::Invalido("texto longo demais"));
        }
        let campos = [
            ("titulo", &*self.titulo),
            ("conteudo", &*self.conteudo),
            ("resumo", &*self.resumo),
        ];
        sanitizar(estado, autor, &campos).await
    }
}

/// Insere a revisão `base + 1` e refaz os links. `Err` com DT409 se a base ficou velha.
async fn gravar(
    conexao: &mut PgConnection,
    documento: i64,
    base: i32,
    autor: i64,
    texto: &Texto,
    anterior: &str,
    restaurada_de: Option<i32>,
) -> Result<(), sqlx::Error> {
    let linhas = diff::comparar(anterior, &texto.conteudo);
    sqlx::query(
        "INSERT INTO revisoes (documento_id, numero, base_numero, autor_id, titulo, conteudo, resumo,
                               linhas_mais, linhas_menos, restaurada_de)
         VALUES ($1, $2 + 1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(documento)
    .bind(base)
    .bind(autor)
    .bind(&texto.titulo)
    .bind(&texto.conteudo)
    .bind(&texto.resumo)
    .bind(linhas.linhas_mais)
    .bind(linhas.linhas_menos)
    .bind(restaurada_de)
    .execute(&mut *conexao)
    .await?;

    sqlx::query("DELETE FROM links WHERE origem_id = $1")
        .bind(documento)
        .execute(&mut *conexao)
        .await?;
    for alvo in wikilinks::alvos(&texto.conteudo) {
        sqlx::query(
            "INSERT INTO links (origem_id, texto_alvo, destino_id) VALUES ($1, $2,
               (SELECT id FROM documentos WHERE lower(titulo) = lower($2) ORDER BY id LIMIT 1))",
        )
        .bind(documento)
        .bind(alvo)
        .execute(&mut *conexao)
        .await?;
    }
    // Quem apontava para o título antigo solta; quem esperava o novo se liga.
    sqlx::query("UPDATE links SET destino_id = NULL WHERE destino_id = $1 AND lower(texto_alvo) <> lower($2)")
        .bind(documento)
        .bind(&texto.titulo)
        .execute(&mut *conexao)
        .await?;
    sqlx::query("UPDATE links SET destino_id = $1 WHERE destino_id IS NULL AND lower(texto_alvo) = lower($2)")
        .bind(documento)
        .bind(&texto.titulo)
        .execute(&mut *conexao)
        .await?;
    Ok(())
}

async fn um(estado: &Estado, sql: &'static str, id: i64) -> Resposta {
    let v: Option<Value> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&estado.cfg.pool)
        .await?;
    v.map(Json).ok_or(Erro::NaoEncontrado)
}

async fn buscar_atual(estado: &Estado, id: i64) -> Resposta {
    um(
        estado,
        "SELECT jsonb_build_object(
            'id', d.id, 'tipo', d.tipo, 'espaco', d.espaco, 'arquivado_em', d.arquivado_em,
            'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo, 'resumo', r.resumo,
            'criada_em', r.criada_em,
            'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo),
            'links', (SELECT coalesce(jsonb_agg(jsonb_build_object('texto', l.texto_alvo, 'destino_id', l.destino_id)
                        ORDER BY l.texto_alvo), '[]') FROM links l WHERE l.origem_id = d.id))
          || CASE WHEN d.espaco = 'hermes' THEN jsonb_build_object('estado_revisao', d.estado_revisao) ELSE '{}' END
         FROM documentos d
         JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
         JOIN usuarios u ON u.id = r.autor_id
         WHERE d.id = $1",
        id,
    )
    .await
}

async fn buscar_revisao(estado: &Estado, id: i64, numero: i32) -> Result<Value, Erro> {
    let v: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo, 'resumo', r.resumo,
            'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos, 'restaurada_de', r.restaurada_de,
            'criada_em', r.criada_em, 'expurgada', r.expurgada_em IS NOT NULL,
            'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo))
         FROM revisoes r JOIN usuarios u ON u.id = r.autor_id
         WHERE r.documento_id = $1 AND r.numero = $2",
    )
    .bind(id)
    .bind(numero)
    .fetch_optional(&estado.cfg.pool)
    .await?;
    v.ok_or(Erro::NaoEncontrado)
}

fn conteudo(revisao: &Value) -> &str {
    revisao["conteudo"].as_str().unwrap_or_default()
}

/// Grava uma edição ou restauração sobre `base`; base velha vira 409 com a versão atual.
async fn nova_revisao(
    estado: &Estado,
    id: i64,
    base: i32,
    autor: i64,
    texto: Texto,
    restaurada_de: Option<i32>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let Json(atual) = buscar_atual(estado, id).await?;
    texto.validar(estado, autor).await?;
    if atual["numero"].as_i64() != Some(base.into()) {
        return Err(Erro::Conflito(atual));
    }
    let mut tx = estado.cfg.pool.begin().await?;
    match gravar(
        &mut tx,
        id,
        base,
        autor,
        &texto,
        conteudo(&atual),
        restaurada_de,
    )
    .await
    {
        Err(e) if codigo(&e).as_deref() == Some("DT409") => {
            drop(tx);
            return Err(Erro::Conflito(buscar_atual(estado, id).await?.0));
        }
        r => r?,
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "numero": base + 1 }))))
}

#[derive(Deserialize)]
pub struct Novo {
    tipo: String,
    espaco: Option<String>,
    titulo: String,
    conteudo: String,
    #[serde(default)]
    resumo: String,
}

pub async fn criar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<Novo>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let espaco = n.espaco.unwrap_or_else(|| "humano".into());
    if !["registro", "doc", "runbook"].contains(&n.tipo.as_str())
        || !["humano", "hermes"].contains(&espaco.as_str())
    {
        return Err(Erro::Invalido("tipo ou espaço desconhecido"));
    }
    let texto = Texto {
        titulo: n.titulo,
        conteudo: n.conteudo,
        resumo: n.resumo,
    };
    let autor = eu.sessao.usuario;
    texto.validar(&estado, autor).await?;
    let mut tx = estado.cfg.pool.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO documentos (espaco, tipo, criado_por) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(espaco)
    .bind(n.tipo)
    .bind(autor)
    .fetch_one(&mut *tx)
    .await?;
    gravar(&mut tx, id, 0, autor, &texto, "", None).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "numero": 1 }))))
}

#[derive(Deserialize)]
pub struct Edicao {
    base_numero: i32,
    titulo: String,
    conteudo: String,
    #[serde(default)]
    resumo: String,
}

pub async fn editar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(e): Corpo<Edicao>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let texto = Texto {
        titulo: e.titulo,
        conteudo: e.conteudo,
        resumo: e.resumo,
    };
    nova_revisao(&estado, id, e.base_numero, eu.sessao.usuario, texto, None).await
}

#[derive(Deserialize)]
pub struct Restauracao {
    numero: i32,
    base_numero: i32,
    #[serde(default)]
    resumo: String,
}

pub async fn restaurar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(r): Corpo<Restauracao>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let antiga = buscar_revisao(&estado, id, r.numero).await?;
    if antiga["expurgada"] == true {
        return Err(Erro::Invalido("revisão expurgada não pode ser restaurada"));
    }
    let texto = Texto {
        titulo: antiga["titulo"].as_str().unwrap_or_default().to_string(),
        conteudo: conteudo(&antiga).to_string(),
        resumo: r.resumo,
    };
    nova_revisao(
        &estado,
        id,
        r.base_numero,
        eu.sessao.usuario,
        texto,
        Some(r.numero),
    )
    .await
}

#[derive(Deserialize)]
pub struct Filtro {
    q: Option<String>,
    tipo: Option<String>,
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Consulta(f): Consulta<Filtro>,
) -> Resposta {
    let q = f.q.filter(|q| !q.trim().is_empty());
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item), '[]') FROM (
           SELECT jsonb_build_object(
             'id', d.id, 'tipo', d.tipo, 'espaco', d.espaco, 'titulo', d.titulo,
             'arquivado_em', d.arquivado_em, 'atualizado_em', r.criada_em,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo)) AS item
           FROM documentos d
           JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
           JOIN usuarios u ON u.id = r.autor_id
           WHERE ($1::text IS NULL OR d.busca @@ websearch_to_tsquery('pt_sem_acento', $1))
             AND ($2::text IS NULL OR d.tipo = $2)
           ORDER BY ts_rank(d.busca, websearch_to_tsquery('pt_sem_acento', coalesce($1, ''))) DESC, r.criada_em DESC
           LIMIT 200) t",
    )
    .bind(q)
    .bind(f.tipo)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

pub async fn atual(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Path(id): Path<i64>,
) -> Resposta {
    buscar_atual(&estado, id).await
}

pub async fn historico(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Path(id): Path<i64>,
) -> Resposta {
    um(
        &estado,
        "SELECT jsonb_build_object('itens', (
           SELECT coalesce(jsonb_agg(jsonb_build_object(
             'numero', r.numero, 'titulo', r.titulo, 'resumo', r.resumo,
             'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos, 'restaurada_de', r.restaurada_de,
             'criada_em', r.criada_em, 'expurgada', r.expurgada_em IS NOT NULL,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo))
             ORDER BY r.numero DESC), '[]')
           FROM revisoes r JOIN usuarios u ON u.id = r.autor_id WHERE r.documento_id = d.id))
         FROM documentos d WHERE d.id = $1",
        id,
    )
    .await
}

pub async fn revisao(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Path((id, numero)): Path<(i64, i32)>,
) -> Resposta {
    buscar_revisao(&estado, id, numero).await.map(Json)
}

#[derive(Deserialize)]
pub struct Intervalo {
    de: i32,
    ate: i32,
}

pub async fn diff(
    State(estado): State<Arc<Estado>>,
    _eu: Autenticado,
    Path(id): Path<i64>,
    Consulta(i): Consulta<Intervalo>,
) -> Result<Json<diff::Diff>, Erro> {
    let de = buscar_revisao(&estado, id, i.de).await?;
    let ate = buscar_revisao(&estado, id, i.ate).await?;
    Ok(Json(diff::comparar(conteudo(&de), conteudo(&ate))))
}

#[derive(Deserialize)]
pub struct Arquivamento {
    arquivado: bool,
}

pub async fn arquivar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(a): Corpo<Arquivamento>,
) -> Result<StatusCode, Erro> {
    sqlx::query("SELECT arquivar_documento($1, $2, $3)")
        .bind(id)
        .bind(eu.sessao.usuario)
        .bind(a.arquivado)
        .execute(&estado.cfg.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
