//! Tokens, identidades de IA e as duas chaves de Configurações › IA (docs/identidade.md). Todas as
//! rotas daqui são só de quem entrou pela tela: nenhum token as alcança.

use std::{collections::HashSet, sync::Arc};

use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{MatchedPath, Path, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::Response,
};
use lastro_core::pacote::resumo;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    acesso::Visao,
    erro::{Corpo, Erro},
    estado::Estado,
    fila::{Mudanca, auditar},
    identidade::ApiTokenProvider,
    sessao::{Autenticado, Sessao, aleatorio},
};

/// O que o banco guarda no lugar do token.
pub(crate) fn hash_do_token(token: &str) -> String {
    resumo(token, "token", "")
}

fn confirmada(eu: &Autenticado) -> Result<(), Erro> {
    eu.sessao
        .confirmado()
        .then_some(())
        .ok_or(Erro::ConfirmarSenha)
}

/// Os tokens de quem pede; quem cuida das IAs vê também os delas.
pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
            'id', t.id, 'nome', t.nome, 'ia', CASE WHEN u.ia THEN u.id END, 'escopos', t.escopos,
            'criado_em', t.criado_em, 'expira_em', t.expira_em, 'usado_em', t.usado_em,
            'vencido', t.expira_em <= now()) ORDER BY t.id DESC), '[]')
         FROM tokens t JOIN usuarios u ON u.id = t.usuario_id
         WHERE t.revogado_em IS NULL AND (t.usuario_id = $1 OR $2 AND u.ia)",
    )
    .bind(v.usuario)
    .bind(v.pode("agentes"))
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(
        json!({ "itens": itens, "agentes": v.pode("agentes") }),
    ))
}

#[derive(Deserialize)]
pub struct Novo {
    nome: String,
    /// `programa` (meu) ou `ia`.
    quem: String,
    #[serde(default)]
    escopos: Vec<String>,
    dias: Option<i32>,
    /// IA que já existe: troca o token dela.
    ia: Option<i64>,
}

const ESCOPOS: [&str; 4] = ["humanos:ler", "humanos:escrever", "ia:ler", "ia:escrever"];

pub async fn criar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<Novo>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    confirmada(&eu)?;
    let nome = n.nome.trim();
    if nome.is_empty() || nome.len() > 100 {
        return Err(Erro::Campo("nome", "nome vazio ou longo demais"));
    }
    let dias = n.dias.unwrap_or(90);
    if !(1..=365).contains(&dias) {
        return Err(Erro::Campo("dias", "validade de 1 a 365 dias"));
    }
    let de_ia = match n.quem.as_str() {
        "programa" => false,
        "ia" => true,
        _ => return Err(Erro::Campo("quem", "quem vai usar: programa ou ia")),
    };
    if !de_ia && (n.escopos.is_empty() || n.escopos.iter().any(|e| !ESCOPOS.contains(&&**e))) {
        return Err(Erro::Campo("escopos", "escolha o que o token pode"));
    }
    if crate::documentos::tem_chave(nome).await? {
        return Err(Erro::PareceChave("nome"));
    }
    if crate::documentos::tem_senha(&estado, nome).await? {
        return Err(Erro::PareceSenha("nome"));
    }
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    let autor = m.ator.usuario;
    let (dono, escopos) = if !de_ia {
        (autor, n.escopos)
    } else {
        // Quem tem o token lê o que a IA lê: não pode ir além do que quem cria já vê.
        m.ator.exigir("agentes")?;
        m.ator.exigir("espaco_ia")?;
        let marcados: Vec<i64> = sqlx::query_scalar("SELECT canal_id FROM ia_canais")
            .fetch_all(&mut *m.tx)
            .await?;
        if marcados.iter().any(|c| !m.ator.canais.contains(c)) {
            return Err(Erro::Proibido);
        }
        let dono = match n.ia {
            Some(id) => {
                exigir_ia(&mut m, id).await?;
                sqlx::query("UPDATE tokens SET revogado_em = now() WHERE usuario_id = $1 AND revogado_em IS NULL")
                    .bind(id)
                    .execute(&mut *m.tx)
                    .await?;
                id
            }
            None => {
                let repetida: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT FROM usuarios WHERE ia AND lower(nome) = lower($1))",
                )
                .bind(nome)
                .fetch_one(&mut *m.tx)
                .await?;
                if repetida {
                    return Err(Erro::Campo("nome", "já existe uma IA com esse nome"));
                }
                let id: i64 = sqlx::query_scalar(
                    "INSERT INTO usuarios (login, nome, tipo) VALUES ($1, $1, 'ia') RETURNING id",
                )
                .bind(nome)
                .fetch_one(&mut *m.tx)
                .await?;
                sqlx::query("INSERT INTO agentes (usuario_id) VALUES ($1)")
                    .bind(id)
                    .execute(&mut *m.tx)
                    .await?;
                id
            }
        };
        (dono, Vec::new())
    };
    let token = format!("lastro_{}", aleatorio());
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO tokens (usuario_id, criado_por, nome, hash, escopos, expira_em)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6)) RETURNING id",
    )
    .bind(dono)
    .bind(autor)
    .bind(nome)
    .bind(hash_do_token(&token))
    .bind(&escopos)
    .bind(dias)
    .fetch_one(&mut *m.tx)
    .await?;
    m.conferir_travas().await?;
    m.tx.commit().await?;
    // A única vez em que o token aparece.
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "token": token })),
    ))
}

pub async fn revogar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<StatusCode, Erro> {
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    let _: i64 = sqlx::query_scalar(
        "UPDATE tokens t SET revogado_em = now() FROM usuarios u
         WHERE t.id = $1 AND u.id = t.usuario_id AND t.revogado_em IS NULL
           AND (t.usuario_id = $2 OR $3 AND u.ia)
         RETURNING t.id",
    )
    .bind(id)
    .bind(m.ator.usuario)
    .bind(m.ator.pode("agentes"))
    .fetch_optional(&mut *m.tx)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    m.conferir_travas().await?;
    m.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn exigir_ia(m: &mut Mudanca, id: i64) -> Result<(), Erro> {
    sqlx::query_scalar::<_, i64>("SELECT id FROM usuarios WHERE id = $1 AND ia")
        .bind(id)
        .fetch_optional(&mut *m.tx)
        .await?
        .map(|_| ())
        .ok_or(Erro::NaoEncontrado)
}

/// As chaves, os canais restritos que quem pede pode marcar e as identidades.
pub async fn ia(State(estado): State<Arc<Estado>>, eu: Autenticado) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    v.exigir("agentes")?;
    let corpo: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'le_humanos', k.le_humanos, 'escreve', k.escreve,
           'paginas', (SELECT count(*) FROM documentos d WHERE d.arquivado_em IS NULL
              AND d.canal_id IN (SELECT h.canal_id FROM canais_da_ia_no_humano() h)),
           'restritos', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                'id', c.id, 'nome', g.nome || ' / ' || c.nome,
                'marcado', EXISTS (SELECT FROM ia_canais m WHERE m.canal_id = c.id))
                ORDER BY lower(g.nome), lower(c.nome)), '[]')
              FROM canais c JOIN categorias g ON g.id = c.categoria_id
              WHERE g.espaco = 'humano' AND c.id = ANY($1)
                AND (quem_ve(g.id, NULL) IS NOT NULL OR quem_ve(NULL, c.id) IS NOT NULL)),
           'agentes', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                'id', u.id, 'nome', u.nome, 'ativa', u.ativo, 'limite_grupos', a.limite_grupos,
                'limite_canais', a.limite_canais, 'limite_escritas', a.limite_escritas)
                ORDER BY lower(u.nome)), '[]')
              FROM agentes a JOIN usuarios u ON u.id = a.usuario_id))
         FROM ia_chaves k",
    )
    .bind(&v.gerencia)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(corpo))
}

#[derive(Deserialize)]
pub struct Chaves {
    le_humanos: bool,
    escreve: bool,
    /// Canais restritos marcados, entre os que quem pede gerencia.
    canais: Vec<i64>,
}

/// Vale no pedido seguinte, inclusive para token já emitido.
pub async fn mudar_chaves(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(c): Corpo<Chaves>,
) -> Result<StatusCode, Erro> {
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    m.ator.exigir("agentes")?;
    confirmada(&eu)?;
    if c.canais.iter().any(|id| !m.ator.gerencia.contains(id)) {
        return Err(Erro::NaoEncontrado);
    }
    sqlx::query("UPDATE ia_chaves SET le_humanos = $1, escreve = $2")
        .bind(c.le_humanos)
        .bind(c.escreve)
        .execute(&mut *m.tx)
        .await?;
    // O que outra pessoa marcou em canal que esta não gerencia fica como está.
    sqlx::query("DELETE FROM ia_canais WHERE canal_id = ANY($1) AND NOT (canal_id = ANY($2))")
        .bind(&m.ator.gerencia)
        .bind(&c.canais)
        .execute(&mut *m.tx)
        .await?;
    sqlx::query("INSERT INTO ia_canais (canal_id) SELECT DISTINCT unnest($1::bigint[]) ON CONFLICT DO NOTHING")
        .bind(&c.canais)
        .execute(&mut *m.tx)
        .await?;
    m.conferir_travas().await?;
    m.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Ajuste {
    /// Falso pausa na hora.
    ativa: Option<bool>,
    limite_grupos: Option<i32>,
    limite_canais: Option<i32>,
    limite_escritas: Option<i32>,
}

pub async fn ajustar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(a): Corpo<Ajuste>,
) -> Result<StatusCode, Erro> {
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    m.ator.exigir("agentes")?;
    exigir_ia(&mut m, id).await?;
    let limites = [a.limite_grupos, a.limite_canais, a.limite_escritas];
    // Pausar é na hora; soltar ou afrouxar pede a senha.
    if a.ativa == Some(true) || limites.iter().any(Option::is_some) {
        confirmada(&eu)?;
    }
    if limites.iter().flatten().any(|l| *l < 0) {
        return Err(Erro::Invalido("limite negativo"));
    }
    if let Some(ativa) = a.ativa {
        sqlx::query("SELECT definir_usuario_ativo($1, $2, 'Configurações › IA')")
            .bind(id)
            .bind(ativa)
            .execute(&mut *m.tx)
            .await?;
    }
    sqlx::query(
        "UPDATE agentes SET limite_grupos = coalesce($2, limite_grupos),
           limite_canais = coalesce($3, limite_canais),
           limite_escritas = coalesce($4, limite_escritas) WHERE usuario_id = $1",
    )
    .bind(id)
    .bind(a.limite_grupos)
    .bind(a.limite_canais)
    .bind(a.limite_escritas)
    .execute(&mut *m.tx)
    .await?;
    let detalhes = json!({ "ativa": a.ativa, "limites": limites });
    m.fechar("ia.alterada", format!("ia:{id}"), detalhes)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Periodo {
    /// `AAAA-MM-DD`, os dois dias inclusive.
    de: String,
    ate: String,
}

/// Arquiva de uma vez o que a IA criou no período. Canal ou grupo com coisa de outra conta fica.
pub async fn arquivar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(p): Corpo<Periodo>,
) -> Result<Json<Value>, Erro> {
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    m.ator.exigir("agentes")?;
    m.ator.exigir("espaco_ia")?;
    exigir_ia(&mut m, id).await?;
    let periodo = "criado_em >= $2::text::date AND criado_em < $3::text::date + 1";
    let data = |e: sqlx::Error| match crate::erro::codigo(&e).as_deref() {
        Some("22007" | "22008") => Erro::Invalido("data inválida"),
        _ => e.into(),
    };
    let ator = m.ator.usuario;
    let paginas = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT arquivar_documento(d.id, $5, true) FROM documentos d
         WHERE d.criado_por = $1 AND d.{periodo} AND d.arquivado_em IS NULL AND d.canal_id = ANY($4)
           AND EXISTS (SELECT FROM canais c JOIN categorias g ON g.id = c.categoria_id
                       WHERE c.id = d.canal_id AND g.espaco = 'ia')"
    )))
    .bind(id)
    .bind(&p.de)
    .bind(&p.ate)
    .bind(&m.ator.canais)
    .bind(ator)
    .execute(&mut *m.tx)
    .await
    .map_err(data)?
    .rows_affected();
    let canais = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE canais c SET arquivado_em = now()
         WHERE c.criado_por = $1 AND c.{periodo} AND c.arquivado_em IS NULL AND c.id = ANY($4)
           AND NOT EXISTS (SELECT FROM documentos d WHERE d.canal_id = c.id AND d.criado_por <> $1)"
    )))
    .bind(id)
    .bind(&p.de)
    .bind(&p.ate)
    .bind(&m.ator.canais)
    .execute(&mut *m.tx)
    .await
    .map_err(data)?
    .rows_affected();
    // Subgrupos primeiro: grupo com subgrupo que fica ativo também fica.
    let mut grupos = 0;
    for nivel in ["g.pai_id IS NOT NULL", "g.pai_id IS NULL"] {
        grupos += sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE categorias g SET arquivada_em = now()
             WHERE g.criado_por = $1 AND g.{periodo} AND g.arquivada_em IS NULL AND g.id = ANY($4)
               AND {nivel}
               AND NOT EXISTS (SELECT FROM canais c WHERE c.categoria_id = g.id AND c.arquivado_em IS NULL)
               AND NOT EXISTS (SELECT FROM categorias s WHERE s.pai_id = g.id
                     AND s.arquivada_em IS NULL AND s.apagada_em IS NULL)"
        )))
        .bind(id)
        .bind(&p.de)
        .bind(&p.ate)
        .bind(&m.ator.categorias)
        .execute(&mut *m.tx)
        .await
        .map_err(data)?
        .rows_affected();
    }
    let feito = json!({ "paginas": paginas, "canais": canais, "grupos": grupos });
    auditar(
        &mut m.tx,
        ator,
        "ia.arquivou",
        &format!("ia:{id}"),
        feito.clone(),
    )
    .await?;
    m.tx.commit().await?;
    Ok(Json(feito))
}

/// Aplica a decisão de Bearer antes de executar qualquer rota da API.
pub async fn porta(
    State(estado): State<Arc<Estado>>,
    mut pedido: Request,
    proximo: Next,
) -> Result<Response, Erro> {
    let Some(portador) = pedido.headers().get(header::AUTHORIZATION) else {
        return Ok(proximo.run(pedido).await);
    };
    let (_, token) = portador
        .to_str()
        .ok()
        .and_then(|v| v.split_once(' '))
        .filter(|(e, _)| e.eq_ignore_ascii_case("bearer"))
        .ok_or(Erro::NaoAutenticado)?;
    let rota = pedido
        .extensions()
        .get::<MatchedPath>()
        .and_then(|r| r.as_str().strip_prefix("/api"))
        .unwrap_or_default();
    let sessao = ApiTokenProvider
        .autenticar(&estado, token, pedido.method().as_str(), rota)
        .await?;
    let ia = sessao.escopos.is_none();
    let anexo = rota == "/anexos/{id}";
    let diff = rota == "/documentos/{id}/diff";
    pedido.extensions_mut().insert(sessao);
    let resposta = proximo.run(pedido).await;
    let binario = anexo
        && resposta
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|tipo| tipo.as_bytes().starts_with(b"image/"));
    if ia && !binario {
        return sem_senhas(&estado, resposta, diff).await;
    }
    Ok(resposta)
}

const LIMITE_LEITURA: usize = 4 * 1024 * 1024;
static LIMPEZAS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Vaga de limpeza e impressões cadastradas; `None` se nenhum segredo tem impressão.
async fn protecao(
    estado: &Estado,
) -> Result<Option<(tokio::sync::SemaphorePermit<'static>, HashSet<Vec<u8>>)>, Erro> {
    let tem_impressoes: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM segredos WHERE cardinality(impressoes) > 0)",
    )
    .fetch_one(&estado.cfg.pool)
    .await?;
    if !tem_impressoes {
        return Ok(None);
    }
    let vaga = tokio::time::timeout(std::time::Duration::from_secs(5), LIMPEZAS.acquire())
        .await
        .map_err(|_| Erro::Limite)?
        .map_err(|_| Erro::Limite)?;
    let impressoes: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT DISTINCT unnest(impressoes) FROM segredos")
            .fetch_all(&estado.cfg.pool)
            .await?;
    Ok(Some((vaga, impressoes.into_iter().collect())))
}

/// Entre as revisões `(documento, número)`, os documentos com senha cadastrada no título, na
/// descrição ou no conteúdo inteiro. A memória resume e corta: precisa procurar antes.
pub(crate) async fn com_senha(
    estado: &Estado,
    revisoes: &[(i64, i32)],
) -> Result<HashSet<i64>, Erro> {
    let mut achados = HashSet::new();
    if revisoes.is_empty() {
        return Ok(achados);
    }
    let Some((mut vaga, mut impressoes)) = protecao(estado).await? else {
        return Ok(achados);
    };
    // Poucas por vez: cada nota vai até 500 KB.
    for lote in revisoes.chunks(8) {
        let (ids, numeros): (Vec<i64>, Vec<i32>) = lote.iter().copied().unzip();
        let notas: Vec<(i64, [String; 3])> = sqlx::query_as::<_, (i64, String, String, String)>(
            "SELECT d.id, r.titulo, coalesce(d.descricao, ''), r.conteudo
             FROM unnest($1::bigint[], $2::int[]) p(id, numero)
             JOIN documentos d ON d.id = p.id
             JOIN revisoes r ON (r.documento_id, r.numero) = (p.id, p.numero)",
        )
        .bind(ids)
        .bind(numeros)
        .fetch_all(&estado.cfg.pool)
        .await?
        .into_iter()
        .map(|(id, titulo, descricao, conteudo)| (id, [titulo, descricao, conteudo]))
        .collect();
        let chave = estado.cfg.chave_hmac.clone();
        let (v, i, com) = tokio::task::spawn_blocking(move || {
            let com: Vec<i64> = notas
                .iter()
                .filter(|(_, campos)| {
                    campos
                        .iter()
                        .any(|c| lastro_core::sanitizador::tem_impressao(&chave, c, &impressoes))
                })
                .map(|n| n.0)
                .collect();
            (vaga, impressoes, com)
        })
        .await
        .map_err(|e| Erro::Interno(e.to_string()))?;
        (vaga, impressoes) = (v, i);
        achados.extend(com);
    }
    Ok(achados)
}

/// Limpa texto antigo que passou a conter uma senha protegida.
async fn sem_senhas(estado: &Estado, resposta: Response, diff: bool) -> Result<Response, Erro> {
    let Some((vaga, impressoes)) = protecao(estado).await? else {
        return Ok(resposta);
    };
    let (mut partes, corpo) = resposta.into_parts();
    let bytes = to_bytes(corpo, LIMITE_LEITURA)
        .await
        .map_err(|_| Erro::Proibido)?;
    let chave = estado.cfg.chave_hmac.clone();
    let corpo = tokio::task::spawn_blocking(move || {
        let _vaga = vaga;
        if bytes.is_empty() {
            return Ok(bytes);
        }
        let mut valor: Value = serde_json::from_slice(&bytes).map_err(|_| Erro::Proibido)?;
        if diff && let Some(blocos) = valor["blocos"].as_array() {
            for excluir in ["removido", "inserido"] {
                let lado: String = blocos
                    .iter()
                    .filter_map(|b| b["trechos"].as_array())
                    .flatten()
                    .filter(|t| t["op"] != excluir)
                    .filter_map(|t| t["texto"].as_str())
                    .collect();
                if lastro_core::sanitizador::tem_impressao(&chave, &lado, &impressoes) {
                    return Err(Erro::Proibido);
                }
            }
        }
        limpar(&mut valor, &chave, &impressoes);
        Ok::<_, Erro>(valor.to_string().into())
    })
    .await
    .map_err(|e| Erro::Interno(e.to_string()))??;
    partes.headers.remove(header::CONTENT_LENGTH);
    Ok(Response::from_parts(partes, Body::from(corpo)))
}

fn limpar(valor: &mut Value, chave: &[u8], impressoes: &HashSet<Vec<u8>>) {
    match valor {
        Value::String(s) if lastro_core::sanitizador::tem_impressao(chave, s, impressoes) => {
            *s = "…".into();
        }
        Value::Array(a) => a.iter_mut().for_each(|v| limpar(v, chave, impressoes)),
        Value::Object(o) => o.values_mut().for_each(|v| limpar(v, chave, impressoes)),
        _ => {}
    }
}

/// Audita a escrita por token na transação que a efetiva.
pub async fn registrar_escrita(
    conexao: &mut sqlx::PgConnection,
    sessao: &Sessao,
    objeto: &str,
) -> Result<(), sqlx::Error> {
    if let Some(id) = sessao.token_id {
        auditar(
            conexao,
            sessao.usuario,
            "token.escrita",
            objeto,
            json!({ "token_id": id }),
        )
        .await?;
    }
    Ok(())
}
