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
    acesso::Visao,
    documentos::{contar_palpite, revelar_para, sanitizar},
    erro::{Corpo, Erro},
    estado::Estado,
    fila::{self, Mudanca},
    permissoes::{Quem, e_membro, equipe_escolhida},
    sessao::Autenticado,
};

fn validar_valor(valor: &str) -> Result<(), Erro> {
    if valor.is_empty() || valor.len() > 10_000 {
        return Err(Erro::Invalido("valor vazio ou longo demais"));
    }
    Ok(())
}

/// Documentos e revisões, antigas inclusive, que já têm a senha escrita. O filtro só barra o que
/// vier depois; estas precisam de atenção. Lista só o que a pessoa vê, sem contar o resto: a tela
/// avisa sempre que pode haver outros lugares. Achar algum conta no limite de palpites.
pub async fn encontrada_em(
    estado: &Estado,
    visao: &Visao,
    ator: i64,
    valor: &str,
) -> Result<Value, Erro> {
    // shortcut: lê todo o histórico a cada cadastro; indexar quando passar de dezenas de MB.
    let linhas: Vec<(i64, i32, String)> = sqlx::query_as(
        "SELECT r.documento_id, r.numero, concat_ws(E'\\n', r.titulo, r.conteudo, r.resumo)
         FROM revisoes r JOIN documentos d ON d.id = r.documento_id
         WHERE d.canal_id = ANY($1) AND r.expurgada_em IS NULL ORDER BY r.documento_id, r.numero",
    )
    .bind(&visao.canais)
    .fetch_all(&estado.cfg.pool)
    .await?;
    let valor = valor.to_string();
    let vistos = tokio::task::spawn_blocking(move || {
        let mut vistos: BTreeMap<i64, Vec<i32>> = BTreeMap::new();
        for (documento, numero, _) in linhas
            .iter()
            .filter(|(_, _, texto)| sanitizador::aparece(&valor, texto))
        {
            vistos.entry(*documento).or_default().push(*numero);
        }
        vistos
    })
    .await
    .map_err(|e| Erro::Interno(e.to_string()))?;
    if !vistos.is_empty() {
        contar_palpite(estado, ator).await?;
    }
    let vistos: Vec<Value> = vistos
        .into_iter()
        .map(|(documento, numeros)| json!({ "documento_id": documento, "numeros": numeros }))
        .collect();
    Ok(json!({ "encontrada_em": vistos }))
}

/// Id de 8 hexadecimais de um segredo novo.
pub fn novo_id() -> Result<String, Erro> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|e| Erro::Interno(e.to_string()))?;
    Ok(format!("{:08x}", u32::from_le_bytes(bytes)))
}

/// Caminho no cofre. Segredo que a pessoa não alcança é 404, igual a inexistente.
async fn permitido(estado: &Estado, visao: &Visao, id: &str) -> Result<String, Erro> {
    if !visao.segredos.iter().any(|s| s == id) {
        return Err(Erro::NaoEncontrado);
    }
    let caminho = sqlx::query_scalar("SELECT caminho_cofre FROM segredos WHERE id = $1")
        .bind(id)
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(caminho)
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    estado.cfg.cofre.disponivel().await?;
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
            'id', s.id, 'rotulo', s.rotulo, 'tipo', s.tipo,
            'grupo_leitura', coalesce((SELECT string_agg(e.nome, ' ou ' ORDER BY lower(e.nome)) FROM reveladores x
                JOIN equipes e ON e.id = x.equipe_id WHERE x.segredo_id = s.id), 'só pessoas escolhidas'),
            'trocado_em', s.trocado_em, 'protegida', cardinality(s.impressoes) > 0,
            'pode_revelar', s.id = ANY($1), 'responsavel', s.responsavel_id = $4,
            'alterado_por', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia))
            ORDER BY s.rotulo), '[]')
         FROM segredos s JOIN usuarios u ON u.id = s.alterado_por
         -- O Administrador vê o que há nos canais dele, para poder mudar quem revela, com rastro.
         WHERE s.id = ANY($1) OR ($2 AND (s.canal_id IS NULL OR s.canal_id = ANY($3)))",
    )
    .bind(&visao.segredos)
    .bind(visao.administrador)
    .bind(&visao.canais)
    .bind(visao.usuario)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

#[derive(Deserialize)]
pub struct Novo {
    rotulo: String,
    tipo: String,
    grupo_leitura: Quem,
    valor: String,
}

pub async fn criar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<Novo>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    estado.cfg.cofre.disponivel().await?;
    let digitado = n.grupo_leitura.digitado();
    for campo in [&*n.rotulo, &*n.tipo].into_iter().chain(digitado) {
        if campo.trim().is_empty() || campo.len() > 200 {
            return Err(Erro::Invalido(
                "rótulo, tipo ou grupo vazio ou longo demais",
            ));
        }
    }
    validar_valor(&n.valor)?;
    let campos = [
        ("rotulo", &*n.rotulo),
        ("tipo", &*n.tipo),
        ("grupo_leitura", digitado.unwrap_or_default()),
    ];
    sanitizar(&estado, eu.sessao.usuario, &campos).await?;
    let impressao = sanitizador::impressao(&estado.cfg.chave_hmac, &n.valor);
    if let Some(i) = &impressao
        && sanitizador::candidatas(&estado.cfg.chave_hmac, &format!("{}\n{}", n.rotulo, n.tipo))
            .contains(i)
    {
        return Err(Erro::PareceSenha("rotulo"));
    }

    let id = novo_id()?;
    // Cofre antes da linha: se o banco falhar sobra um valor órfão, nunca um segredo sem valor.
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    let (equipe, grupo_leitura) = equipe_escolhida(&estado, &mut m, &n.grupo_leitura).await?;
    if !m.ator.emergencia && !e_membro(&mut m.tx, m.ator.usuario, equipe).await? {
        return Err(Erro::Proibido);
    }
    estado.cfg.cofre.gravar(&id, &n.valor).await?;
    let protegida = impressao.is_some();
    sqlx::query(
        "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por, responsavel_id)
         VALUES ($1, $2, $3, $1, $4, $5, $6, $6, $6)",
    )
    .bind(&id)
    .bind(n.rotulo)
    .bind(n.tipo)
    .bind(grupo_leitura)
    .bind(impressao.into_iter().collect::<Vec<_>>())
    .bind(eu.sessao.usuario)
    .execute(&mut *m.tx)
    .await?;
    revelar_para(&mut m.tx, &id, eu.sessao.usuario, Some(equipe)).await?;
    m.tx.commit().await?;
    let placeholder = format!("{{{{secret:{id}}}}}");
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let mut corpo = encontrada_em(&estado, &visao, eu.sessao.usuario, &n.valor).await?;
    corpo["id"] = id.into();
    corpo["placeholder"] = placeholder.into();
    corpo["protegida"] = protegida.into();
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
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let caminho = permitido(&estado, &visao, &id).await?;
    // Trocar também responde onde o valor aparece: respeita o limite de palpites.
    sanitizar(&estado, eu.sessao.usuario, &[]).await?;
    let impressao = sanitizador::impressao(&estado.cfg.chave_hmac, &t.valor);
    let protegida = impressao.is_some();
    // Impressão antes do cofre: uma falha no meio só deixa uma impressão a mais.
    sqlx::query("UPDATE segredos SET impressoes = impressoes || $2 WHERE id = $1")
        .bind(&id)
        .bind(impressao.into_iter().collect::<Vec<_>>())
        .execute(&estado.cfg.pool)
        .await?;
    // "Trocado" só é confirmado depois de o cofre aceitar o valor.
    let mut tx = estado.cfg.pool.begin().await?;
    fila::entre_mudancas(&mut tx).await?;
    sqlx::query("SELECT FROM segredos WHERE id = $1 FOR NO KEY UPDATE")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    // De novo, na transação que grava: quem saiu da lista no meio do caminho não troca.
    let agora = Visao::ler(&mut tx, &eu.sessao).await?;
    if !agora.segredos.contains(&id) {
        return Err(Erro::NaoEncontrado);
    }
    sqlx::query("UPDATE segredos SET alterado_por = $2, trocado_em = now() WHERE id = $1")
        .bind(&id)
        .bind(eu.sessao.usuario)
        .execute(&mut *tx)
        .await?;
    // shortcut: a fila espera o cofre (até o tempo limite de 5 s por pedido); se pesar, versionar
    // o valor no cofre e apontar a versão no banco.
    estado.cfg.cofre.gravar(&caminho, &t.valor).await?;
    tx.commit().await?;
    let mut corpo = encontrada_em(&estado, &visao, eu.sessao.usuario, &t.valor).await?;
    corpo["protegida"] = protegida.into();
    Ok(Json(corpo))
}

pub async fn revelar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<Json<Value>, Erro> {
    estado.cfg.cofre.disponivel().await?;
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let caminho = permitido(&estado, &visao, &id).await?;
    if !eu.sessao.confirmado() {
        return Err(Erro::ConfirmarSenha);
    }
    // De novo logo antes do cofre: a conferência do AD pode ter vencido desde a leitura acima.
    let visao = Visao::de(&estado, &eu.sessao).await?;
    permitido(&estado, &visao, &id).await?;
    // Fora de transação: quando a consulta volta, o registro já está gravado.
    sqlx::query("SELECT auditar($1, 'segredo.revelado', 'segredo:' || $2)")
        .bind(eu.sessao.usuario)
        .bind(&id)
        .execute(&estado.cfg.pool)
        .await?;
    let valor = estado.cfg.cofre.ler(&caminho).await?;
    Ok(Json(json!({ "valor": valor })))
}
