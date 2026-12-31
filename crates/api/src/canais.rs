//! Grupos de canais (`categorias`) e canais. Mudar exige Gerenciar no alvo. O campo `grupo_leitura`
//! é o atalho das telas para a lista de acesso (ver `permissoes`).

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
    fila::{Mudanca, auditar},
    permissoes::{Alvo, Exigencia, concluir, conferir, definir_leitores, fotografar, listas_ia},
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
    if lastro_core::chaves::achar(nome).is_some() {
        return Err(Erro::PareceChave("nome"));
    }
    Ok(())
}

fn repetido(e: sqlx::Error) -> Erro {
    if codigo(&e).as_deref() == Some("23505") {
        return Erro::Invalido("já existe com esse nome");
    }
    e.into()
}

async fn espaco_de(conexao: &mut PgConnection, categoria: i64) -> Result<String, Erro> {
    let espaco = sqlx::query_scalar("SELECT espaco FROM categorias WHERE id = $1")
        .bind(categoria)
        .fetch_optional(conexao)
        .await?;
    espaco.ok_or(Erro::NaoEncontrado)
}

/// No espaço IA quem vê é quem tem o poder `espaco_ia`: não há lista.
fn sem_quem_ve(espaco: &str, grupo: Option<&str>) -> Result<(), Erro> {
    if espaco == "ia" && grupo.is_some() {
        return Err(Erro::Invalido("o espaço IA não tem quem vê"));
    }
    Ok(())
}

/// Poder para criar um grupo de canais naquele espaço.
fn exigir_criacao(v: &Visao, espaco: &str) -> Result<(), Erro> {
    v.exigir(if espaco == "ia" {
        "espaco_ia"
    } else {
        "canais"
    })
}

/// 404 se não vê; 403 se vê e não gerencia.
fn exigir_gerencia(ve: &[i64], gerencia: &[i64], id: i64) -> Result<(), Erro> {
    if !ve.contains(&id) {
        return Err(Erro::NaoEncontrado);
    }
    gerencia.contains(&id).then_some(()).ok_or(Erro::Proibido)
}

/// O "quem vê" como está gravado, no formato das telas.
async fn quem_ve(conexao: &mut PgConnection, alvo: Alvo) -> Result<Option<String>, Erro> {
    let (grupo, canal) = match alvo {
        Alvo::Grupo(g) => (Some(g), None),
        Alvo::Canal(c) => (None, Some(c)),
    };
    let quem = sqlx::query_scalar("SELECT quem_ve($1, $2)")
        .bind(grupo)
        .bind(canal)
        .fetch_one(conexao)
        .await?;
    Ok(quem)
}

/// O "quem vê" pedido é outro que o gravado? Devolver o mesmo não mexe em nada.
async fn difere(m: &mut Mudanca, alvo: Alvo, novo: Option<&str>) -> Result<bool, Erro> {
    let atual = quem_ve(&mut m.tx, alvo).await?;
    let minusculo = |s: &str| s.trim().to_lowercase();
    Ok(atual.as_deref().map(minusculo) != novo.map(minusculo))
}

/// Reescreve a lista só se o que veio difere do que está gravado: devolver o mesmo não mexe em
/// nada, mesmo numa lista mais rica do que este campo consegue dizer. Mudar exige senha confirmada.
async fn aplicar_quem_ve(
    estado: &Estado,
    eu: &Autenticado,
    m: &mut Mudanca,
    alvo: Alvo,
    novo: Option<&str>,
) -> Result<(), Erro> {
    if !difere(m, alvo, novo).await? {
        return Ok(());
    }
    if !eu.sessao.confirmado() {
        return Err(Erro::ConfirmarSenha);
    }
    m.exigir_ad().await?;
    definir_leitores(estado, m, alvo, novo).await
}

pub async fn listar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let categorias: Value = sqlx::query_scalar(
        "WITH ng AS MATERIALIZED (SELECT * FROM niveis_de_grupo($3)),
              nc AS MATERIALIZED (SELECT * FROM niveis_de_canal($3))
         SELECT coalesce(jsonb_agg(jsonb_build_object(
            'nivel', (SELECT nivel FROM ng WHERE ng.categoria_id = g.id),
            'id', g.id, 'nome', g.nome, 'espaco', g.espaco, 'ordem', g.ordem, 'grupo_leitura', quem_ve(g.id, NULL),
            'arquivada_em', g.arquivada_em, 'pai_id', g.pai_id,
            'canais', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                'nivel', (SELECT nivel FROM nc WHERE nc.canal_id = c.id),
                'id', c.id, 'nome', c.nome, 'ordem', c.ordem,
                'grupo_leitura', quem_ve(NULL, c.id), 'arquivado_em', c.arquivado_em,
                'restrito', quem_ve(g.id, NULL) IS NOT NULL OR quem_ve(NULL, c.id) IS NOT NULL,
                'informacoes', (SELECT count(*) FROM documentos d WHERE d.canal_id = c.id))
                ORDER BY c.ordem, lower(c.nome)), '[]')
              FROM canais c WHERE c.categoria_id = g.id AND c.id = ANY($2)))
            ORDER BY g.ordem, lower(g.nome)), '[]')
         FROM categorias g WHERE g.id = ANY($1)",
    )
    .bind(&v.categorias)
    .bind(&v.canais)
    .bind(v.usuario)
    .fetch_one(&estado.cfg.pool)
    .await?;
    let mut categorias = categorias;
    if eu.sessao.por_token() {
        sem_nomes(&mut categorias, &v);
    }
    Ok(Json(json!({ "categorias": categorias })))
}

/// Token não vê pessoas nem equipes: sai o "quem vê", e o nível é o que o token alcança.
fn sem_nomes(categorias: &mut Value, v: &Visao) {
    let limpar = |item: &mut Value, nivel: u8| {
        item["grupo_leitura"] = Value::Null;
        item["nivel"] = nivel.into();
    };
    for g in categorias.as_array_mut().into_iter().flatten() {
        let mut maior = 1;
        for c in g["canais"].as_array_mut().into_iter().flatten() {
            let id = c["id"].as_i64().unwrap_or_default();
            let nivel = if v.escreve.contains(&id) { 2 } else { 1 };
            maior = maior.max(nivel);
            limpar(c, nivel);
        }
        limpar(g, maior);
    }
}

/// Antes de a IA criar: o limite da identidade e, sem `mesmo_assim`, os nomes parecidos no espaço.
async fn conferir_ia(
    m: &mut Mudanca,
    tabela: &str,
    nome: &str,
    mesmo_assim: bool,
) -> Result<(), Erro> {
    if !m.ator.agente {
        return Ok(());
    }
    let (limite, visiveis, vivo) = match tabela {
        "categorias" => ("limite_grupos", &m.ator.categorias, "apagada_em IS NULL"),
        _ => ("limite_canais", &m.ator.canais, "NOT canal_apagado(id)"),
    };
    let cheio: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT (SELECT count(*) FROM {tabela} WHERE criado_por = $1 AND {vivo}) >= {limite}
         FROM agentes WHERE usuario_id = $1"
    )))
    .bind(m.ator.usuario)
    .fetch_one(&mut *m.tx)
    .await?;
    if cheio {
        return Err(Erro::Limite);
    }
    if mesmo_assim {
        return Ok(());
    }
    let parecidos: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', id, 'nome', nome) ORDER BY id), '[]')
         FROM {tabela} WHERE id = ANY($1) AND similarity(unaccent(nome), unaccent($2)) > 0.3"
    )))
    .bind(visiveis)
    .bind(nome)
    .fetch_one(&mut *m.tx)
    .await?;
    if parecidos.as_array().is_some_and(|p| !p.is_empty()) {
        return Err(Erro::Parecidos(parecidos));
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Categoria {
    nome: String,
    /// `humano` (padrão) ou `ia`. Não muda depois de criado.
    espaco: Option<String>,
    /// O grupo de cima. Não muda depois de criado.
    pai_id: Option<i64>,
    #[serde(default)]
    ordem: i32,
    #[serde(deserialize_with = "explicito")]
    grupo_leitura: Option<String>,
    #[serde(default)]
    arquivada: bool,
    previa: Option<String>,
    /// IA: cria mesmo havendo nome parecido.
    #[serde(default)]
    mesmo_assim: bool,
}

/// Grava o grupo de canais, sem lista de acesso, e o evento de auditoria.
pub(crate) async fn inserir_categoria(
    conexao: &mut PgConnection,
    nome: &str,
    ordem: i32,
    autor: i64,
    espaco: &str,
    pai: Option<i64>,
) -> Result<i64, Erro> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO categorias (nome, ordem, criado_por, espaco, pai_id)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(nome)
    .bind(ordem)
    .bind(autor)
    .bind(espaco)
    .bind(pai)
    .fetch_one(&mut *conexao)
    .await
    .map_err(repetido)?;
    let mut detalhes = json!({ "nome": nome, "espaco": espaco });
    if let Some(pai) = pai {
        detalhes["pai"] = pai.into();
    }
    let objeto = format!("categoria:{id}");
    auditar(conexao, autor, "categoria.criada", &objeto, detalhes).await?;
    Ok(id)
}

/// Como `inserir_categoria`, para um canal, que nasce herdando o grupo.
pub(crate) async fn inserir_canal(
    conexao: &mut PgConnection,
    categoria: i64,
    nome: &str,
    ordem: i32,
    autor: i64,
) -> Result<i64, Erro> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO canais (categoria_id, nome, ordem, criado_por) VALUES ($1, $2, $3, $4) RETURNING id",
    )
    .bind(categoria)
    .bind(nome)
    .bind(ordem)
    .bind(autor)
    .fetch_one(&mut *conexao)
    .await
    .map_err(repetido)?;
    let detalhes = json!({ "nome": nome, "categoria": categoria });
    auditar(
        conexao,
        autor,
        "canal.criado",
        &format!("canal:{id}"),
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
    if let Some(pai) = c.pai_id {
        return criar_subgrupo(&estado, &eu, pai, &c).await;
    }
    let espaco = c.espaco.as_deref().unwrap_or("humano");
    exigir_criacao(&Visao::de(&estado, &eu.sessao).await?, espaco)?;
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    if !["humano", "ia"].contains(&espaco) {
        return Err(Erro::Invalido("espaço desconhecido"));
    }
    sem_quem_ve(espaco, c.grupo_leitura.as_deref())?;
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    exigir_criacao(&m.ator, espaco)?;
    conferir_ia(&mut m, "categorias", &c.nome, c.mesmo_assim).await?;
    let antes = match c.grupo_leitura {
        Some(_) => Some(fotografar(&mut m.tx).await?),
        None => None,
    };
    let id = inserir_categoria(&mut m.tx, &c.nome, c.ordem, m.ator.usuario, espaco, None).await?;
    if espaco == "humano" {
        // Restringir um grupo novo também é mudar permissão.
        if c.grupo_leitura.is_some() && !eu.sessao.confirmado() {
            return Err(Erro::ConfirmarSenha);
        }
        grupo_novo(&estado, &mut m, id, c.grupo_leitura.as_deref()).await?;
    }
    if let Some(antes) = antes {
        let contexto = format!("categoria.criada{}{:?}", c.nome, c.grupo_leitura);
        let exigencia = Exigencia {
            visto: c.previa.as_deref(),
            vinculo: None,
            revelam: None,
            novo: Some(("grupo", id, &c.nome)),
        };
        conferir(&estado, &mut m, antes, &contexto, exigencia).await?;
    }
    m.conferir_travas().await?;
    crate::tokens::registrar_escrita(&mut m.tx, &eu.sessao, &format!("categoria:{id}")).await?;
    m.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

/// Subgrupo: pede Gerenciar no grupo de cima, herda espaço e acesso, e não tem lista própria.
async fn criar_subgrupo(
    estado: &Estado,
    eu: &Autenticado,
    pai: i64,
    c: &Categoria,
) -> Result<(StatusCode, Json<Value>), Erro> {
    validar(&c.nome, None)?;
    if c.grupo_leitura.is_some() {
        return Err(Erro::Invalido("o acesso do subgrupo é o do grupo de cima"));
    }
    let mut m = Mudanca::abrir(estado, eu).await?;
    exigir_gerencia(&m.ator.categorias, &m.ator.gerencia_grupos, pai)?;
    let (espaco, subgrupo, arquivado): (String, bool, bool) = sqlx::query_as(
        "SELECT espaco, pai_id IS NOT NULL, arquivada_em IS NOT NULL FROM categorias WHERE id = $1",
    )
    .bind(pai)
    .fetch_one(&mut *m.tx)
    .await?;
    if c.espaco.as_ref().is_some_and(|pedido| *pedido != espaco) {
        return Err(Erro::Invalido("o subgrupo fica no espaço do grupo de cima"));
    }
    if subgrupo {
        return Err(Erro::Invalido("subgrupo não tem subgrupo"));
    }
    if arquivado {
        return Err(Erro::Invalido("o grupo de cima está arquivado"));
    }
    conferir_ia(&mut m, "categorias", &c.nome, c.mesmo_assim).await?;
    let autor = m.ator.usuario;
    let id = inserir_categoria(&mut m.tx, &c.nome, c.ordem, autor, &espaco, Some(pai)).await?;
    m.conferir_travas().await?;
    crate::tokens::registrar_escrita(&mut m.tx, &eu.sessao, &format!("categoria:{id}")).await?;
    m.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

/// Apaga o grupo e os subgrupos. É lógico: tudo fica no banco e some para todos.
pub async fn apagar_categoria(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<StatusCode, Erro> {
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    exigir_gerencia(&m.ator.categorias, &m.ator.gerencia_grupos, id)?;
    // A IA não apaga (docs/espacos.md).
    if m.ator.agente {
        return Err(Erro::Proibido);
    }
    if !eu.sessao.confirmado() {
        return Err(Erro::ConfirmarSenha);
    }
    m.exigir_ad().await?;
    let (nome, subgrupos, canais, paginas, alheio): (String, i64, i64, i64, bool) = sqlx::query_as(
        "WITH g AS (SELECT id FROM categorias WHERE (id = $1 OR pai_id = $1) AND apagada_em IS NULL),
              c AS (SELECT id FROM canais WHERE categoria_id IN (SELECT id FROM g))
         SELECT (SELECT nome FROM categorias WHERE id = $1), (SELECT count(*) - 1 FROM g),
           (SELECT count(*) FROM c),
           (SELECT count(*) FROM documentos WHERE canal_id IN (SELECT id FROM c)),
           EXISTS (SELECT FROM c WHERE id <> ALL($2))",
    )
    .bind(id)
    .bind(&m.ator.gerencia)
    .fetch_one(&mut *m.tx)
    .await?;
    if alheio {
        return Err(Erro::Invalido("há canal neste grupo que você não gerencia"));
    }
    sqlx::query(
        "UPDATE categorias SET apagada_em = now(), apagada_por = $2
         WHERE (id = $1 OR pai_id = $1) AND apagada_em IS NULL",
    )
    .bind(id)
    .bind(m.ator.usuario)
    .execute(&mut *m.tx)
    .await?;
    let detalhes =
        json!({ "nome": nome, "subgrupos": subgrupos, "canais": canais, "paginas": paginas });
    m.fechar("categoria.apagada", format!("categoria:{id}"), detalhes)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lista de um grupo recém-criado: quem lê, e Gerenciar para quem criou.
pub(crate) async fn grupo_novo(
    estado: &Estado,
    m: &mut Mudanca,
    id: i64,
    quem: Option<&str>,
) -> Result<(), Erro> {
    definir_leitores(estado, m, Alvo::Grupo(id), quem).await?;
    if !m.ator.emergencia {
        sqlx::query(
            "INSERT INTO acessos (categoria_id, usuario_id, nivel) VALUES ($1, $2, 3) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(m.ator.usuario)
        .execute(&mut *m.tx)
        .await?;
    }
    Ok(())
}

pub async fn alterar_categoria(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(c): Corpo<Categoria>,
) -> Result<StatusCode, Erro> {
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    exigir_gerencia(&m.ator.categorias, &m.ator.gerencia_grupos, id)?;
    let espaco = espaco_de(&mut m.tx, id).await?;
    if c.espaco.as_ref().is_some_and(|novo| *novo != espaco) {
        return Err(Erro::Invalido("o espaço de um grupo não muda"));
    }
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    let (pai, pai_arquivado): (Option<i64>, bool) = sqlx::query_as(
        "SELECT g.pai_id, p.arquivada_em IS NOT NULL
         FROM categorias g LEFT JOIN categorias p ON p.id = g.pai_id WHERE g.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *m.tx)
    .await?;
    if c.pai_id.is_some() && c.pai_id != pai {
        return Err(Erro::Invalido("o grupo de cima não muda"));
    }
    let alvo = Alvo::Grupo(id);
    let mut muda = espaco == "humano" && difere(&mut m, alvo, c.grupo_leitura.as_deref()).await?;
    // Subgrupo: `null` ou o herdado não mexem em nada.
    if pai.is_some() {
        if muda && c.grupo_leitura.is_some() {
            return Err(Erro::Invalido("o acesso do subgrupo é o do grupo de cima"));
        }
        muda = false;
    }
    let antes = match muda {
        true => {
            m.listas_ia = listas_ia(&mut m.tx).await?;
            Some(fotografar(&mut m.tx).await?)
        }
        false => None,
    };
    let muda_arquivo: bool =
        sqlx::query_scalar("SELECT (arquivada_em IS NOT NULL) <> $2 FROM categorias WHERE id = $1")
            .bind(id)
            .bind(c.arquivada)
            .fetch_one(&mut *m.tx)
            .await?;
    if muda_arquivo {
        if !c.arquivada && pai_arquivado {
            return Err(Erro::Invalido("o grupo de cima está arquivado"));
        }
        let alheio = "WITH g AS (SELECT id, criado_por FROM categorias
                          WHERE (id = $1 OR pai_id = $1) AND apagada_em IS NULL)
            SELECT EXISTS (SELECT FROM g WHERE g.criado_por IS DISTINCT FROM $2
            UNION ALL SELECT FROM canais c JOIN g ON g.id = c.categoria_id WHERE c.criado_por IS DISTINCT FROM $2
            UNION ALL SELECT FROM documentos d JOIN canais c ON c.id = d.canal_id
                      JOIN g ON g.id = c.categoria_id WHERE d.criado_por <> $2)";
        m.ator.so_o_que_criou(&mut m.tx, alheio, id).await?;
        // Os subgrupos vão junto; na volta, só os arquivados no mesmo instante. Antes do de cima.
        sqlx::query(
            "UPDATE categorias s SET arquivada_em = CASE WHEN $2 THEN now() END FROM categorias p
             WHERE p.id = $1 AND s.pai_id = p.id AND s.apagada_em IS NULL
               AND s.arquivada_em IS NOT DISTINCT FROM p.arquivada_em",
        )
        .bind(id)
        .bind(c.arquivada)
        .execute(&mut *m.tx)
        .await?;
    }
    sqlx::query(
        "UPDATE categorias SET nome = $2, ordem = $3,
             arquivada_em = CASE WHEN $4 THEN coalesce(arquivada_em, now()) END
         WHERE id = $1",
    )
    .bind(id)
    .bind(&c.nome)
    .bind(c.ordem)
    .bind(c.arquivada)
    .execute(&mut *m.tx)
    .await
    .map_err(repetido)?;
    if muda {
        aplicar_quem_ve(&estado, &eu, &mut m, alvo, c.grupo_leitura.as_deref()).await?;
    }
    let detalhes =
        json!({ "nome": c.nome, "grupo_leitura": c.grupo_leitura, "arquivada": c.arquivada });
    let objeto = format!("categoria:{id}");
    match antes {
        Some(antes) => {
            let visto = c.previa.as_deref();
            concluir(
                &estado,
                m,
                antes,
                visto,
                "categoria.alterada",
                objeto,
                detalhes,
            )
            .await?;
        }
        None => {
            crate::tokens::registrar_escrita(&mut m.tx, &eu.sessao, &objeto).await?;
            m.fechar("categoria.alterada", objeto, detalhes).await?;
        }
    }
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
    previa: Option<String>,
    #[serde(default)]
    mesmo_assim: bool,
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
    previa: Option<String>,
}

pub async fn criar_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(c): Corpo<NovoCanal>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    let v = &m.ator;
    exigir_gerencia(&v.categorias, &v.gerencia_grupos, c.categoria_id)?;
    let espaco = espaco_de(&mut m.tx, c.categoria_id).await?;
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    conferir_ia(&mut m, "canais", &c.nome, c.mesmo_assim).await?;
    let autor = m.ator.usuario;
    let antes = match c.grupo_leitura {
        Some(_) => Some(fotografar(&mut m.tx).await?),
        None => None,
    };
    let id = inserir_canal(&mut m.tx, c.categoria_id, &c.nome, c.ordem, autor).await?;
    if let Some(antes) = antes {
        let alvo = Alvo::Canal(id);
        aplicar_quem_ve(&estado, &eu, &mut m, alvo, c.grupo_leitura.as_deref()).await?;
        let contexto = format!(
            "canal.criado{}{}{:?}",
            c.categoria_id, c.nome, c.grupo_leitura
        );
        let exigencia = Exigencia {
            visto: c.previa.as_deref(),
            vinculo: None,
            revelam: None,
            novo: Some(("canal", id, &c.nome)),
        };
        conferir(&estado, &mut m, antes, &contexto, exigencia).await?;
    }
    m.conferir_travas().await?;
    crate::tokens::registrar_escrita(&mut m.tx, &eu.sessao, &format!("canal:{id}")).await?;
    m.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

pub async fn alterar_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(c): Corpo<Canal>,
) -> Result<StatusCode, Erro> {
    validar(&c.nome, c.grupo_leitura.as_deref())?;
    let mut m = Mudanca::abrir(&estado, &eu).await?;
    exigir_gerencia(&m.ator.canais, &m.ator.gerencia, id)?;
    let de: i64 = sqlx::query_scalar("SELECT categoria_id FROM canais WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *m.tx)
        .await?;
    if de != c.categoria_id {
        // Trocar de grupo muda quem vê: exige gerenciar o destino e a senha confirmada.
        exigir_gerencia(&m.ator.categorias, &m.ator.gerencia_grupos, c.categoria_id)?;
        if !eu.sessao.confirmado() {
            return Err(Erro::ConfirmarSenha);
        }
        m.exigir_ad().await?;
    }
    let espaco = espaco_de(&mut m.tx, c.categoria_id).await?;
    if espaco_de(&mut m.tx, de).await? != espaco {
        return Err(Erro::Invalido("canal não muda de espaço"));
    }
    sem_quem_ve(&espaco, c.grupo_leitura.as_deref())?;
    let alvo = Alvo::Canal(id);
    let troca_lista =
        espaco == "humano" && difere(&mut m, alvo, c.grupo_leitura.as_deref()).await?;
    let antes = match troca_lista || de != c.categoria_id {
        true => {
            m.listas_ia = listas_ia(&mut m.tx).await?;
            Some(fotografar(&mut m.tx).await?)
        }
        false => None,
    };
    let muda_arquivo: bool =
        sqlx::query_scalar("SELECT (arquivado_em IS NOT NULL) <> $2 FROM canais WHERE id = $1")
            .bind(id)
            .bind(c.arquivado)
            .fetch_one(&mut *m.tx)
            .await?;
    if muda_arquivo {
        let alheio = "SELECT EXISTS (SELECT FROM canais c WHERE c.id = $1 AND c.criado_por IS DISTINCT FROM $2
            UNION ALL SELECT FROM documentos d WHERE d.canal_id = $1 AND d.criado_por <> $2)";
        m.ator.so_o_que_criou(&mut m.tx, alheio, id).await?;
    }
    sqlx::query(
        "UPDATE canais SET categoria_id = $2, nome = $3, ordem = $4,
             arquivado_em = CASE WHEN $5 THEN coalesce(arquivado_em, now()) END
         WHERE id = $1",
    )
    .bind(id)
    .bind(c.categoria_id)
    .bind(&c.nome)
    .bind(c.ordem)
    .bind(c.arquivado)
    .execute(&mut *m.tx)
    .await
    .map_err(repetido)?;
    if troca_lista {
        aplicar_quem_ve(&estado, &eu, &mut m, alvo, c.grupo_leitura.as_deref()).await?;
    }
    let detalhes = json!({ "nome": c.nome, "grupo_leitura": c.grupo_leitura,
                           "categoria": c.categoria_id, "arquivado": c.arquivado });
    let objeto = format!("canal:{id}");
    match antes {
        Some(antes) => {
            let visto = c.previa.as_deref();
            concluir(&estado, m, antes, visto, "canal.alterado", objeto, detalhes).await?;
        }
        None => {
            crate::tokens::registrar_escrita(&mut m.tx, &eu.sessao, &objeto).await?;
            m.fechar("canal.alterado", objeto, detalhes).await?;
        }
    }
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
    let (itens, mais): (Value, bool) = sqlx::query_as(
        "WITH recentes AS MATERIALIZED (
           SELECT id FROM documentos
           WHERE canal_id = $1 AND arquivado_em IS NULL AND ($2::bigint IS NULL OR id < $2)
           ORDER BY id DESC LIMIT ($3 + 1)
         ), candidatos AS MATERIALIZED (
           SELECT d.id, row_number() OVER (ORDER BY d.id DESC) AS posicao,
             sum(512 + 6::bigint * (octet_length(r.titulo) + octet_length(r.conteudo)
               + octet_length(c.nome) + octet_length(c.login)
               + octet_length(u.nome) + octet_length(u.login)))
               OVER (ORDER BY d.id DESC) AS bytes
           FROM recentes p JOIN documentos d ON d.id = p.id
           JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
           JOIN usuarios u ON u.id = r.autor_id
           JOIN usuarios c ON c.id = d.criado_por
         ), pagina AS MATERIALIZED (
           SELECT id FROM candidatos WHERE posicao <= $3 AND (posicao = 1 OR bytes <= $4)
         )
         SELECT coalesce(jsonb_agg(jsonb_build_object(
             'id', d.id, 'tipo', d.tipo, 'numero', r.numero, 'titulo', r.titulo, 'conteudo', r.conteudo,
             'criado_em', d.criado_em, 'atualizado_em', r.criada_em,
             'autor', jsonb_build_object('nome', c.nome, 'login', c.login, 'ativo', c.ativo, 'ia', c.ia),
             'editor', jsonb_build_object('nome', u.nome, 'login', u.login, 'ativo', u.ativo, 'ia', u.ia)
           ) ORDER BY d.id), '[]'), count(*) < (SELECT count(*) FROM candidatos)
         FROM pagina p
         JOIN documentos d ON d.id = p.id
         JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
         JOIN usuarios u ON u.id = r.autor_id
         JOIN usuarios c ON c.id = d.criado_por",
    )
    .bind(id)
    .bind(p.antes)
    .bind(limite)
    // Seis bytes por byte de texto cobrem os escapes do JSON.
    .bind(3 * 1024 * 1024_i64)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens, "mais": mais })))
}
