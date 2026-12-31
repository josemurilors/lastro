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
use lastro_core::{chaves, diff, ocultos, sanitizador, secoes, wikilinks};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{
    acesso::{Visao, exigir_ativo},
    erro::{Consulta, Corpo, Erro, codigo},
    estado::Estado,
    fila,
    memoria::{fontes, titulos_da_pagina},
    permissoes::{Quem, e_membro, equipe_escolhida, previa, publico_do_movimento},
    segredos::{encontrada_em, novo_id},
    sessao::{Autenticado, auditar},
};

type Resposta = Result<Json<Value>, Erro>;

const RECUSAS: usize = 5;
const JANELA: Duration = Duration::from_secs(900);

/// Com `recusar`, registra uma recusa, a não ser que a pessoa já esteja no limite.
/// Devolve se ela estava no limite.
pub(crate) fn no_limite(estado: &Estado, ator: i64, recusar: bool) -> bool {
    let mut mapa = estado.recusas.lock().unwrap();
    let lista = mapa.entry(ator).or_default();
    lista.retain(|t| t.elapsed() < JANELA);
    let cheia = lista.len() >= RECUSAS;
    if recusar && !cheia {
        lista.push(Instant::now());
    }
    cheia
}

/// O texto contém uma senha cadastrada? Não audita nem conta tentativa: use `sanitizar` para o
/// que vem de uma pessoa pela API.
pub(crate) async fn tem_senha(estado: &Estado, texto: &str) -> Result<bool, Erro> {
    let (chave, texto) = (estado.cfg.chave_hmac.clone(), texto.to_string());
    let candidatas = tokio::task::spawn_blocking(move || sanitizador::candidatas(&chave, &texto))
        .await
        .map_err(|e| Erro::Interno(e.to_string()))?;
    if candidatas.is_empty() {
        return Ok(false);
    }
    let acha = sqlx::query_scalar("SELECT EXISTS (SELECT FROM segredos WHERE impressoes && $1)")
        .bind(candidatas)
        .fetch_one(&estado.cfg.pool)
        .await?;
    Ok(acha)
}

/// O texto contém uma chave ou token de formato conhecido?
pub(crate) async fn tem_chave(texto: &str) -> Result<bool, Erro> {
    let texto = texto.to_string();
    tokio::task::spawn_blocking(move || chaves::achar(&texto).is_some())
        .await
        .map_err(|e| Erro::Interno(e.to_string()))
}

/// 422 se algum campo contém uma senha cadastrada ou uma chave de formato conhecido. Toda recusa é
/// auditada, e quem acumula 5 senhas em 15 minutos recebe 429, para o filtro não servir de oráculo.
/// A chave não conta: reconhecer o formato não revela nada do cofre.
pub async fn sanitizar(
    estado: &Estado,
    ator: i64,
    campos: &[(&'static str, &str)],
) -> Result<(), Erro> {
    if no_limite(estado, ator, false) {
        return Err(Erro::MuitasTentativas);
    }
    for &(nome, texto) in campos {
        if tem_chave(texto).await? {
            auditar(
                estado,
                Some(ator),
                "texto.barrado",
                json!({ "campo": nome, "motivo": "chave" }),
            )
            .await?;
            return Err(Erro::PareceChave(nome));
        }
    }
    for &(nome, texto) in campos {
        let acha = tem_senha(estado, texto).await?;
        if acha {
            recusa(estado, ator, nome).await?;
            return Err(Erro::PareceSenha(nome));
        }
    }
    // Quem estourou o limite enquanto este pedido era conferido também não aprende nada.
    if no_limite(estado, ator, false) {
        return Err(Erro::MuitasTentativas);
    }
    Ok(())
}

/// Uma senha cadastrada que apareceu: conta no limite e audita, sem o texto e sem dizer qual.
/// `Err` se a pessoa já estava no limite.
pub(crate) async fn recusa(estado: &Estado, ator: i64, campo: &str) -> Result<(), Erro> {
    // Conferir e contar numa trava só: palpites simultâneos não passam do limite.
    if no_limite(estado, ator, true) {
        return Err(Erro::MuitasTentativas);
    }
    auditar(
        estado,
        Some(ator),
        "texto.barrado",
        json!({ "campo": campo }),
    )
    .await?;
    Ok(())
}

/// Registra um palpite sobre senha alheia: conta no mesmo limite das recusas.
pub async fn contar_palpite(estado: &Estado, ator: i64) -> Result<(), Erro> {
    no_limite(estado, ator, true);
    auditar(estado, Some(ator), "senha.encontrada", json!({})).await
}

/// Um `||valor||` que vai virar segredo.
pub(crate) struct Oculto {
    id: String,
    valor: String,
    rotulo: String,
}

/// Troca cada `||valor||` do conteúdo por `{{secret:id}}`. Nada vai ao cofre aqui.
pub(crate) fn ocultar(texto: &mut Texto) -> Result<Vec<Oculto>, Erro> {
    for outro in [&texto.titulo, &texto.resumo] {
        if ocultos::achar(outro).map_or(true, |a| !a.is_empty()) {
            return Err(Erro::Invalido(
                "use || || só no conteúdo, não no título nem no motivo",
            ));
        }
    }
    let achados = ocultos::achar(&texto.conteudo).map_err(|_| {
        Erro::Invalido(
            "há || sem par numa linha; feche as barras ou ponha o trecho num bloco de código",
        )
    })?;
    let mut novos = Vec::new();
    for o in achados.into_iter().rev() {
        if o.valor.len() > 10_000 {
            return Err(Erro::Invalido("senha longa demais"));
        }
        let id = novo_id()?;
        texto
            .conteudo
            .replace_range(o.inicio..o.fim, &format!("{{{{secret:{id}}}}}"));
        let nome = if o.nome.is_empty() {
            "Senha".into()
        } else {
            o.nome
        };
        let rotulo = format!("{nome} · {}", texto.titulo)
            .chars()
            .take(200)
            .collect();
        novos.push(Oculto {
            id,
            valor: o.valor,
            rotulo,
        });
    }
    novos.reverse();
    // O mesmo valor escrito fora das barras ficaria em claro. Abaixo de 4 caracteres o acaso domina.
    for o in novos.iter().filter(|o| o.valor.chars().count() >= 4) {
        for (campo, t) in [
            ("titulo", &texto.titulo),
            ("conteudo", &texto.conteudo),
            ("resumo", &texto.resumo),
        ] {
            if t.contains(&o.valor) {
                return Err(Erro::PareceSenha(campo));
            }
        }
    }
    Ok(novos)
}

/// Quem revela uma senha nascida num documento, além de quem a escreveu.
struct Grupo {
    equipe: i64,
    nome: String,
}

/// No espaço IA, os Administradores; no espaço Humanos, o que a pessoa escolher, sem padrão.
async fn grupo_dos_segredos(
    estado: &Estado,
    eu: &Autenticado,
    canal: i64,
    escolhido: Option<&Quem>,
) -> Result<Grupo, Erro> {
    // Criar senha é escolher quem a revela: só quem entrou pela tela.
    if eu.sessao.por_token() {
        return Err(Erro::Invalido("um token não cria senha: tire o || ||"));
    }
    estado.cfg.cofre.disponivel().await.map_err(|_| {
        Erro::Indisponivel(
            "cofre indisponível: a senha entre || || não foi guardada e nada foi salvo",
        )
    })?;
    let mut m = fila::Mudanca::abrir(estado, eu).await?;
    let da_ia: Option<(i64, String)> = sqlx::query_as(
        "SELECT e.id, e.nome FROM equipes e JOIN atribuicoes t ON t.equipe_id = e.id
         JOIN papeis p ON p.id = t.papel_id AND p.admin
         WHERE EXISTS (SELECT FROM canais c JOIN categorias g ON g.id = c.categoria_id
                       WHERE c.id = $1 AND g.espaco = 'ia')
         ORDER BY e.id LIMIT 1",
    )
    .bind(canal)
    .fetch_optional(&mut *m.tx)
    .await?;
    let (equipe, nome) = match da_ia {
        Some(g) => g,
        None => {
            let quem = escolhido
                .filter(|q| {
                    q.digitado()
                        .is_none_or(|n| !n.trim().is_empty() && n.len() <= 200)
                })
                .ok_or(Erro::EscolherGrupo)?;
            equipe_escolhida(estado, &mut m, quem).await?
        }
    };
    if !m.ator.emergencia && !e_membro(&mut m.tx, m.ator.usuario, equipe).await? {
        return Err(Erro::Proibido);
    }
    m.tx.commit().await?;
    Ok(Grupo { equipe, nome })
}

/// Cofre antes de qualquer texto: se o banco falhar depois, sobra um valor órfão, nunca o inverso.
async fn guardar_no_cofre(estado: &Estado, novos: &[Oculto]) -> Result<(), Erro> {
    for o in novos {
        estado
            .cfg
            .cofre
            .gravar(&o.id, &o.valor)
            .await
            .map_err(|e| {
                eprintln!("{}", e.0);
                Erro::Indisponivel("o cofre falhou: a senha não foi guardada e nada foi salvo")
            })?;
    }
    Ok(())
}

/// Põe a equipe e quem criou na lista de quem revela. A emergência fica fora das listas.
pub(crate) async fn revelar_para(
    conexao: &mut PgConnection,
    segredo: &str,
    autor: i64,
    equipe: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO reveladores (segredo_id, usuario_id, equipe_id)
         SELECT $1, id, NULL::bigint FROM usuarios WHERE id = $2 AND NOT emergencia
         UNION ALL SELECT $1, NULL, $3 WHERE $3::bigint IS NOT NULL",
    )
    .bind(segredo)
    .bind(autor)
    .bind(equipe)
    .execute(conexao)
    .await?;
    Ok(())
}

async fn inserir_segredos(
    estado: &Estado,
    conexao: &mut PgConnection,
    novos: &[Oculto],
    grupo: Option<&Grupo>,
    canal: i64,
    autor: i64,
) -> Result<(), sqlx::Error> {
    let Some(grupo) = grupo else {
        return Ok(());
    };
    for o in novos {
        let impressao = sanitizador::impressao(&estado.cfg.chave_hmac, &o.valor);
        sqlx::query(
            "INSERT INTO segredos (id, rotulo, tipo, caminho_cofre, grupo_leitura, impressoes, criado_por, alterado_por, canal_id, responsavel_id)
             VALUES ($1, $2, 'senha', $1, $3, $4, $5, $5, $6, $5)",
        )
        .bind(&o.id)
        .bind(&o.rotulo)
        .bind(&grupo.nome)
        .bind(impressao.into_iter().collect::<Vec<_>>())
        .bind(autor)
        .bind(canal)
        .execute(&mut *conexao)
        .await?;
        revelar_para(conexao, &o.id, autor, Some(grupo.equipe)).await?;
    }
    Ok(())
}

/// O que a resposta diz de cada segredo novo: onde o valor já estava escrito.
async fn relatar(
    estado: &Estado,
    visao: &Visao,
    autor: i64,
    novos: &[Oculto],
) -> Result<Vec<Value>, Erro> {
    let mut itens = Vec::new();
    for o in novos {
        let mut item = encontrada_em(estado, visao, autor, &o.valor).await?;
        item["id"] = o.id.clone().into();
        item["protegida"] = sanitizador::impressao(&estado.cfg.chave_hmac, &o.valor)
            .is_some()
            .into();
        itens.push(item);
    }
    Ok(itens)
}

pub(crate) struct Texto {
    pub(crate) titulo: String,
    pub(crate) conteudo: String,
    pub(crate) resumo: String,
}

impl Texto {
    pub(crate) fn medidas(&self) -> Result<(), Erro> {
        if self.titulo.trim().is_empty() || self.titulo.len() > 300 {
            return Err(Erro::Invalido("título vazio ou longo demais"));
        }
        // O índice de busca do Postgres não passa de 1 MB.
        if self.conteudo.len() > 500_000 || self.resumo.len() > 1000 {
            return Err(Erro::Invalido("texto longo demais"));
        }
        Ok(())
    }

    async fn validar(&self, estado: &Estado, autor: i64) -> Result<(), Erro> {
        self.medidas()?;
        let campos = [
            ("titulo", &*self.titulo),
            ("conteudo", &*self.conteudo),
            ("resumo", &*self.resumo),
        ];
        sanitizar(estado, autor, &campos).await
    }
}

/// Cria o documento e a revisão 1 na transação dada. Quem chama já conferiu canal e texto.
pub(crate) async fn inserir(
    conexao: &mut PgConnection,
    canal: i64,
    tipo: &str,
    autor: i64,
    texto: &Texto,
) -> Result<i64, sqlx::Error> {
    let linhas = contagem("", &texto.conteudo).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO documentos (canal_id, tipo, criado_por) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(canal)
    .bind(tipo)
    .bind(autor)
    .fetch_one(&mut *conexao)
    .await?;
    gravar(conexao, id, 0, autor, texto, linhas, None).await?;
    Ok(id)
}

/// Insere a revisão `base + 1` e refaz os links. `Err` com DT409 se a base ficou velha.
pub(crate) async fn gravar(
    conexao: &mut PgConnection,
    documento: i64,
    base: i32,
    autor: i64,
    texto: &Texto,
    (mais, menos): (i32, i32),
    restaurada_de: Option<i32>,
) -> Result<(), sqlx::Error> {
    crate::anexos::vincular(conexao, documento, autor, &texto.conteudo).await?;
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
    .bind(mais)
    .bind(menos)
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

/// A revisão `base + 1` fica com as fontes da revisão `de`; as expurgadas o banco não deixa entrar.
pub(crate) async fn manter_fontes(
    conexao: &mut PgConnection,
    documento: i64,
    de: i32,
    base: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO fontes (documento_id, revisao, fonte_id, fonte_revisao)
         SELECT documento_id, $3 + 1, fonte_id, fonte_revisao FROM fontes
         WHERE documento_id = $1 AND revisao = $2",
    )
    .bind(documento)
    .bind(de)
    .bind(base)
    .execute(conexao)
    .await?;
    Ok(())
}

/// Entra na fila, trava o documento e devolve o canal em que ele está agora.
pub(crate) async fn travar(conexao: &mut PgConnection, id: i64) -> Result<i64, Erro> {
    fila::entre_mudancas(conexao).await?;
    sqlx::query_scalar("SELECT canal_id FROM documentos WHERE id = $1 FOR NO KEY UPDATE")
        .bind(id)
        .fetch_optional(conexao)
        .await?
        .ok_or(Erro::NaoEncontrado)
}

/// A permissão de novo, na transação que grava: quem a perdeu no meio do caminho não grava.
async fn conferir_na_gravacao(
    conexao: &mut PgConnection,
    eu: &Autenticado,
    canal: i64,
    grupo: Option<&Grupo>,
) -> Result<Visao, Erro> {
    fila::entre_mudancas(conexao).await?;
    let v = Visao::ler(conexao, &eu.sessao).await?;
    v.exigir_escrita(canal)?;
    if let Some(g) = grupo
        && !v.emergencia
        && !e_membro(conexao, v.usuario, g.equipe).await?
    {
        return Err(Erro::Proibido);
    }
    Ok(v)
}

async fn um(estado: &Estado, visao: &Visao, sql: &'static str, id: i64) -> Resposta {
    let v: Option<Value> = sqlx::query_scalar(sql)
        .bind(id)
        .bind(&visao.canais)
        .fetch_optional(&estado.cfg.pool)
        .await?;
    v.map(Json).ok_or(Erro::NaoEncontrado)
}

async fn buscar_atual(estado: &Estado, visao: &Visao, id: i64) -> Resposta {
    um(
        estado,
        visao,
        "SELECT jsonb_build_object(
            'id', d.id, 'tipo', d.tipo, 'canal_id', d.canal_id, 'espaco', g.espaco, 'arquivado_em', d.arquivado_em,
            'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo, 'resumo', r.resumo,
            'criada_em', r.criada_em,
            'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia),
            'links', (SELECT coalesce(jsonb_agg(jsonb_build_object('texto', l.texto_alvo, 'destino_id',
                        (SELECT a.id FROM documentos a WHERE lower(a.titulo) = lower(l.texto_alvo)
                         AND a.canal_id = ANY($2) ORDER BY a.id LIMIT 1))
                        ORDER BY l.texto_alvo), '[]') FROM links l WHERE l.origem_id = d.id))
          || CASE WHEN g.espaco = 'ia' THEN jsonb_build_object('estado_revisao', d.estado_revisao) ELSE '{}' END
         FROM documentos d
         JOIN canais c ON c.id = d.canal_id
         JOIN categorias g ON g.id = c.categoria_id
         JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
         JOIN usuarios u ON u.id = r.autor_id
         WHERE d.id = $1 AND d.canal_id = ANY($2)",
        id,
    )
    .await
}

async fn buscar_revisao(
    estado: &Estado,
    visao: &Visao,
    id: i64,
    numero: i32,
) -> Result<Value, Erro> {
    let v: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo, 'resumo', r.resumo,
            'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos, 'restaurada_de', r.restaurada_de,
            'criada_em', r.criada_em, 'expurgada', r.expurgada_em IS NOT NULL,
            'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia))
         FROM revisoes r JOIN usuarios u ON u.id = r.autor_id
         JOIN documentos d ON d.id = r.documento_id
         WHERE r.documento_id = $1 AND r.numero = $2 AND d.canal_id = ANY($3)",
    )
    .bind(id)
    .bind(numero)
    .bind(&visao.canais)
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
    eu: &Autenticado,
    id: i64,
    base: i32,
    mut texto: Texto,
    grupo_segredo: Option<&Quem>,
    restaurada_de: Option<i32>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let autor = eu.sessao.usuario;
    let visao = Visao::de(estado, &eu.sessao).await?;
    let Json(atual) = buscar_atual(estado, &visao, id).await?;
    let canal = atual["canal_id"].as_i64().unwrap_or_default();
    visao.exigir_escrita(canal)?;
    let novos = ocultar(&mut texto)?;
    texto.validar(estado, autor).await?;
    if atual["numero"].as_i64() != Some(base.into()) {
        return Err(Erro::Conflito(atual));
    }
    // Canal arquivado ainda aceita correção de texto.
    let mut grupo = None;
    if !novos.is_empty() {
        grupo = Some(grupo_dos_segredos(estado, eu, canal, grupo_segredo).await?);
        guardar_no_cofre(estado, &novos).await?;
    }
    let linhas = contagem(conteudo(&atual), &texto.conteudo).await?;
    let mut tx = estado.cfg.pool.begin().await?;
    let canal = travar(&mut tx, id).await?;
    conferir_na_gravacao(&mut tx, eu, canal, grupo.as_ref()).await?;
    inserir_segredos(estado, &mut tx, &novos, grupo.as_ref(), canal, autor).await?;
    match gravar(&mut tx, id, base, autor, &texto, linhas, restaurada_de).await {
        Err(e) if codigo(&e).as_deref() == Some("DT409") => {
            drop(tx);
            return Err(Erro::Conflito(buscar_atual(estado, &visao, id).await?.0));
        }
        r => r?,
    }
    // Editar mantém as fontes; restaurar traz as da restaurada.
    manter_fontes(&mut tx, id, restaurada_de.unwrap_or(base), base).await?;
    // O que a IA muda volta a "não revisado".
    if visao.agente {
        sqlx::query("UPDATE documentos SET estado_revisao = 'nao_revisado' WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    crate::tokens::registrar_escrita(&mut tx, &eu.sessao, &format!("documento:{id}")).await?;
    tx.commit().await?;
    let segredos = relatar(estado, &visao, autor, &novos).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "numero": base + 1, "segredos": segredos })),
    ))
}

#[derive(Deserialize)]
pub struct Novo {
    tipo: String,
    canal_id: i64,
    titulo: String,
    conteudo: String,
    #[serde(default)]
    resumo: String,
    grupo_segredo: Option<Quem>,
}

pub async fn criar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<Novo>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    if !["registro", "doc", "runbook"].contains(&n.tipo.as_str()) {
        return Err(Erro::Invalido("tipo desconhecido"));
    }
    let visao = Visao::de(&estado, &eu.sessao).await?;
    visao.canal_para_escrita(&estado, n.canal_id).await?;
    let mut texto = Texto {
        titulo: n.titulo,
        conteudo: n.conteudo,
        resumo: n.resumo,
    };
    let autor = eu.sessao.usuario;
    let novos = ocultar(&mut texto)?;
    texto.validar(&estado, autor).await?;
    let mut grupo = None;
    if !novos.is_empty() {
        let escolhido = n.grupo_segredo.as_ref();
        grupo = Some(grupo_dos_segredos(&estado, &eu, n.canal_id, escolhido).await?);
        guardar_no_cofre(&estado, &novos).await?;
    }
    let mut tx = estado.cfg.pool.begin().await?;
    conferir_na_gravacao(&mut tx, &eu, n.canal_id, grupo.as_ref()).await?;
    exigir_ativo(&mut tx, n.canal_id).await?;
    inserir_segredos(&estado, &mut tx, &novos, grupo.as_ref(), n.canal_id, autor).await?;
    let id = inserir(&mut tx, n.canal_id, &n.tipo, autor, &texto).await?;
    crate::tokens::registrar_escrita(&mut tx, &eu.sessao, &format!("documento:{id}")).await?;
    tx.commit().await?;
    let segredos = relatar(&estado, &visao, autor, &novos).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "numero": 1, "segredos": segredos })),
    ))
}

#[derive(Deserialize)]
pub struct Edicao {
    base_numero: i32,
    titulo: String,
    conteudo: String,
    #[serde(default)]
    resumo: String,
    grupo_segredo: Option<Quem>,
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
    let grupo = e.grupo_segredo.as_ref();
    nova_revisao(&estado, &eu, id, e.base_numero, texto, grupo, None).await
}

#[derive(Deserialize)]
pub struct Restauracao {
    numero: i32,
    base_numero: i32,
    #[serde(default)]
    resumo: String,
    grupo_segredo: Option<Quem>,
}

pub async fn restaurar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(r): Corpo<Restauracao>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let antiga = buscar_revisao(&estado, &visao, id, r.numero).await?;
    if antiga["expurgada"] == true {
        return Err(Erro::Invalido("revisão expurgada não pode ser restaurada"));
    }
    let texto = Texto {
        titulo: antiga["titulo"].as_str().unwrap_or_default().to_string(),
        conteudo: conteudo(&antiga).to_string(),
        resumo: r.resumo,
    };
    let grupo = r.grupo_segredo.as_ref();
    nova_revisao(
        &estado,
        &eu,
        id,
        r.base_numero,
        texto,
        grupo,
        Some(r.numero),
    )
    .await
}

#[derive(Deserialize)]
pub struct Mudanca {
    canal_id: i64,
    previa: Option<String>,
}

/// Move o documento entre canais; exige enxergar os dois. Sair da IA conta como revisão por quem
/// moveu; entrar nela volta a "não revisado".
pub async fn mover(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(m): Corpo<Mudanca>,
) -> Result<StatusCode, Erro> {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    visao.exigir_escrita(visao.documento(&estado, id).await?)?;
    visao.canal_para_escrita(&estado, m.canal_id).await?;
    let autor = eu.sessao.usuario;
    let mut tx = estado.cfg.pool.begin().await?;
    let de = travar(&mut tx, id).await?;
    let v = conferir_na_gravacao(&mut tx, &eu, de, None).await?;
    v.exigir_escrita(m.canal_id)?;
    if de != m.canal_id {
        fila::exigir_ad(&mut tx, autor).await?;
        let (antes, depois) = publico_do_movimento(&mut tx, de, m.canal_id).await?;
        let contexto = format!("documento:{id} {de} {}", m.canal_id);
        let chave = &estado.cfg.chave_hmac;
        let (mut efeito, vazio, codigo) =
            previa(&mut tx, chave, &v, &antes, &depois, &contexto, "").await?;
        if !vazio && m.previa.as_deref() != Some(codigo.as_str()) {
            efeito["previa"] = codigo.into();
            return Err(Erro::Previa(efeito));
        }
        let (espaco_de, espaco_para): (String, String) = sqlx::query_as(
            "SELECT a.espaco, b.espaco FROM canais x JOIN categorias a ON a.id = x.categoria_id,
                    canais y JOIN categorias b ON b.id = y.categoria_id
             WHERE x.id = $1 AND y.id = $2",
        )
        .bind(de)
        .bind(m.canal_id)
        .fetch_one(&mut *tx)
        .await?;
        let mut detalhes = json!({ "de": de, "para": m.canal_id });
        if espaco_de != espaco_para {
            detalhes["revisado"] = json!(espaco_de == "ia");
        }
        sqlx::query(
            "UPDATE documentos SET canal_id = $2,
               estado_revisao = CASE WHEN $3 THEN 'revisado' WHEN $4 THEN 'nao_revisado' ELSE estado_revisao END
             WHERE id = $1",
        )
        .bind(id)
        .bind(m.canal_id)
        .bind(espaco_de == "ia" && espaco_para != "ia")
        .bind(espaco_de != "ia" && espaco_para == "ia")
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT auditar($1, 'documento.movido', 'documento:' || $2, $3)")
            .bind(eu.sessao.usuario)
            .bind(id)
            .bind(detalhes)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Filtro {
    q: Option<String>,
    tipo: Option<String>,
    canal: Option<i64>,
    catalogo: Option<bool>,
}

/// Resultados que levam trecho: os que a tela de busca mostra.
const COM_TRECHO: usize = 20;

/// Põe em cada resultado o trecho que mais casa e a seção dele. Fica sem trecho o que só casou no
/// título ou ainda não foi indexado. `\u{1}` e `\u{2}` cercam os termos achados.
async fn por_trechos(
    estado: &Estado,
    visao: &Visao,
    q: &str,
    itens: &mut [Value],
) -> Result<(), Erro> {
    let ids: Vec<i64> = itens
        .iter()
        .take(COM_TRECHO)
        .filter_map(|i| i["id"].as_i64())
        .collect();
    let achados: Vec<(i64, i32, String, String)> = sqlx::query_as(
        r"WITH p AS (
            SELECT websearch_to_tsquery('pt_sem_acento', $2) AS consulta,
                   tsvector_to_array(to_tsvector('pt_sem_acento', $2)) AS termos
          )
          SELECT d.id, t.secao, r.conteudo,
                 ts_headline('pt_sem_acento',
                   regexp_replace(regexp_replace(
                     convert_from(substring(convert_to(r.conteudo, 'UTF8') FROM t.inicio + 1 FOR t.fim - t.inicio), 'UTF8'),
                     '\{\{secret:[0-9a-f]{8}\}\}', '•••', 'g'),
                     '^#{1,6}\s+|\*\*|`+|\[\[|\]\]', '', 'gn'),
                   p.consulta,
                   'MaxWords=24, MinWords=12, StartSel=' || chr(1) || ', StopSel=' || chr(2))
          FROM p CROSS JOIN documentos d
          JOIN revisoes r ON (r.documento_id, r.numero) = (d.id, d.revisao_atual)
          CROSS JOIN LATERAL (
            SELECT m.inicio, m.fim, m.secao FROM memoria_trechos m
            WHERE (m.documento_id, m.revisao) = (d.id, d.revisao_atual) AND m.termos && p.termos
            ORDER BY (SELECT count(*) FROM unnest(p.termos) x WHERE x = ANY(m.termos)) DESC, m.inicio
            LIMIT 1
          ) t
          WHERE d.id = ANY($1) AND d.canal_id = ANY($3) AND r.expurgada_em IS NULL",
    )
    .bind(ids)
    .bind(q)
    .bind(&visao.canais)
    .fetch_all(&estado.cfg.pool)
    .await?;
    for (id, secao, conteudo, trecho) in achados {
        let Some(item) = itens.iter_mut().find(|i| i["id"] == id) else {
            continue;
        };
        item["trecho"] = json!(trecho);
        // O título que a página mostra acima do achado, e a âncora dele.
        let inicio = secoes::cortar(&conteudo)
            .get(secao as usize)
            .map(|s| s.texto);
        if let Some(texto) = inicio
            && let Some(t) = titulos_da_pagina(&conteudo).ate(&conteudo, texto)
        {
            item["secao"] = json!({ "titulo": t.texto, "ancora": t.ancora });
        }
    }
    Ok(())
}

/// Lista até 200 resultados ou o catálogo completo de páginas visíveis sem filtros.
pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Consulta(f): Consulta<Filtro>,
) -> Resposta {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let q = f.q.filter(|q| !q.trim().is_empty());
    let completo = f.catalogo == Some(true) && q.is_none() && f.tipo.is_none() && f.canal.is_none();
    let mut itens: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(item), '[]') FROM (
           SELECT jsonb_build_object(
             'id', d.id, 'tipo', d.tipo, 'canal_id', d.canal_id, 'espaco', g.espaco, 'titulo', d.titulo,
             'arquivado_em', d.arquivado_em, 'atualizado_em', r.criada_em,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia)) AS item
           FROM documentos d
           JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
           JOIN usuarios u ON u.id = r.autor_id
           JOIN canais c ON c.id = d.canal_id
           JOIN categorias g ON g.id = c.categoria_id
           WHERE d.canal_id = ANY($3) AND ($4::bigint IS NULL OR d.canal_id = $4)
             AND ($1::text IS NULL OR d.busca @@ websearch_to_tsquery('pt_sem_acento', $1))
             AND ($2::text IS NULL OR d.tipo = $2)
           ORDER BY ts_rank(d.busca, websearch_to_tsquery('pt_sem_acento', coalesce($1, ''))) DESC, r.criada_em DESC
           LIMIT $5) t",
    )
    .bind(&q)
    .bind(f.tipo)
    .bind(&visao.canais)
    .bind(f.canal)
    .bind((!completo).then_some(200_i64))
    .fetch_one(&estado.cfg.pool)
    .await?;
    // A IA tem `lembrar`, que omite a nota inteira se houver senha nela.
    if let (Some(q), false, Some(itens)) = (q, visao.agente, itens.as_array_mut()) {
        por_trechos(&estado, &visao, &q, itens).await?;
    }
    Ok(Json(json!({ "itens": itens })))
}

pub async fn atual(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Resposta {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let Json(mut atual) = buscar_atual(&estado, &visao, id).await?;
    let numero = atual["numero"].as_i64().unwrap_or_default() as i32;
    atual["fontes"] = json!(fontes(&estado, &visao, id, numero).await?);
    Ok(Json(atual))
}

pub async fn historico(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Resposta {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    um(
        &estado,
        &visao,
        "SELECT jsonb_build_object('itens', (
           SELECT coalesce(jsonb_agg(jsonb_build_object(
             'numero', r.numero, 'titulo', r.titulo, 'resumo', r.resumo,
             'linhas_mais', r.linhas_mais, 'linhas_menos', r.linhas_menos, 'restaurada_de', r.restaurada_de,
             'criada_em', r.criada_em, 'expurgada', r.expurgada_em IS NOT NULL,
             'autor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia))
             ORDER BY r.numero DESC), '[]')
           FROM revisoes r JOIN usuarios u ON u.id = r.autor_id WHERE r.documento_id = d.id))
         FROM documentos d WHERE d.id = $1 AND d.canal_id = ANY($2)",
        id,
    )
    .await
}

pub async fn revisao(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path((id, numero)): Path<(i64, i32)>,
) -> Resposta {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    buscar_revisao(&estado, &visao, id, numero).await.map(Json)
}

#[derive(Deserialize)]
pub struct Intervalo {
    de: i32,
    ate: i32,
}

pub async fn diff(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Consulta(i): Consulta<Intervalo>,
) -> Result<Json<diff::Diff>, Erro> {
    let visao = Visao::de(&estado, &eu.sessao).await?;
    let de = buscar_revisao(&estado, &visao, id, i.de).await?;
    let ate = buscar_revisao(&estado, &visao, id, i.ate).await?;
    Ok(Json(comparar(conteudo(&de), conteudo(&ate)).await?))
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
    let visao = Visao::de(&estado, &eu.sessao).await?;
    visao.exigir_escrita(visao.documento(&estado, id).await?)?;
    let mut tx = estado.cfg.pool.begin().await?;
    let canal = travar(&mut tx, id).await?;
    conferir_na_gravacao(&mut tx, &eu, canal, None).await?;
    let alheio = "SELECT EXISTS (SELECT FROM documentos WHERE id = $1 AND criado_por <> $2)";
    visao.so_o_que_criou(&mut tx, alheio, id).await?;
    let gravou = sqlx::query(
        "SELECT arquivar_documento($1, $2, $3) FROM documentos
         WHERE id = $1 AND (arquivado_em IS NOT NULL) <> $3",
    )
    .bind(id)
    .bind(eu.sessao.usuario)
    .bind(a.arquivado)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    if gravou {
        crate::tokens::registrar_escrita(&mut tx, &eu.sessao, &format!("documento:{id}")).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

static COMPARACOES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

async fn comparar(antes: &str, depois: &str) -> Result<diff::Diff, sqlx::Error> {
    let vaga = COMPARACOES.acquire().await.map_err(std::io::Error::other)?;
    let (antes, depois) = (antes.to_owned(), depois.to_owned());
    tokio::task::spawn_blocking(move || {
        let _vaga = vaga;
        diff::comparar(&antes, &depois)
    })
    .await
    .map_err(|e| std::io::Error::other(e).into())
}

/// Conta linhas alteradas antes de travar o documento.
pub(crate) async fn contagem(antes: &str, depois: &str) -> Result<(i32, i32), sqlx::Error> {
    let diff = comparar(antes, depois).await?;
    Ok((diff.linhas_mais, diff.linhas_menos))
}
