//! API de contas, equipes, papéis, acessos e reveladores (docs/permissoes.md). Toda escrita exige
//! senha confirmada, passa pela fila de `fila::Mudanca` e, quando abre ou fecha acesso, só grava
//! depois que quem pede devolve o código da prévia de quem ganha e quem perde.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use lastro_core::sanitizador;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};

use crate::{
    acesso::Visao,
    documentos::sanitizar,
    erro::{Corpo, Erro, codigo},
    estado::Estado,
    fila::Mudanca,
    sessao::{self, Autenticado},
};

const VALIDADE_DA_SENHA_INICIAL: &str = "72 hours";

/// Um grupo de canais ou um canal.
#[derive(Clone, Copy)]
pub enum Alvo {
    Grupo(i64),
    Canal(i64),
}

impl Alvo {
    fn colunas(self) -> (Option<i64>, Option<i64>) {
        match self {
            Alvo::Grupo(g) => (Some(g), None),
            Alvo::Canal(c) => (None, Some(c)),
        }
    }

    fn objeto(self) -> String {
        match self {
            Alvo::Grupo(g) => format!("categoria:{g}"),
            Alvo::Canal(c) => format!("canal:{c}"),
        }
    }
}

fn confirmada(eu: &Autenticado) -> Result<(), Erro> {
    eu.sessao
        .confirmado()
        .then_some(())
        .ok_or(Erro::ConfirmarSenha)
}

fn repetido(e: sqlx::Error) -> Erro {
    if codigo(&e).as_deref() == Some("23505") {
        return Erro::Invalido("já existe com esse nome");
    }
    e.into()
}

fn nome_valido(nome: &str) -> Result<(), Erro> {
    if nome.trim().is_empty() || nome.len() > 100 {
        return Err(Erro::Invalido("nome vazio ou longo demais"));
    }
    if lastro_core::chaves::achar(nome).is_some() {
        return Err(Erro::PareceChave("nome"));
    }
    Ok(())
}

/// Pessoas que podem entrar em equipe, papel ou lista: existem, estão ativas e não são a
/// emergência.
async fn conferir_pessoas(conexao: &mut PgConnection, ids: &[i64]) -> Result<(), Erro> {
    let validas: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM usuarios WHERE id = ANY($1) AND ativo AND NOT emergencia AND NOT ia",
    )
    .bind(ids)
    .fetch_one(conexao)
    .await?;
    let pedidas = ids.iter().collect::<BTreeSet<_>>().len() as i64;
    (validas == pedidas)
        .then_some(())
        .ok_or(Erro::Invalido("há pessoa inexistente ou desativada"))
}

async fn conferir_equipes(conexao: &mut PgConnection, ids: &[i64]) -> Result<(), Erro> {
    let validas: i64 = sqlx::query_scalar("SELECT count(*) FROM equipes WHERE id = ANY($1)")
        .bind(ids)
        .fetch_one(conexao)
        .await?;
    (validas == ids.iter().collect::<BTreeSet<_>>().len() as i64)
        .then_some(())
        .ok_or(Erro::Invalido("há equipe inexistente"))
}

pub async fn e_membro(conexao: &mut PgConnection, usuario: i64, equipe: i64) -> Result<bool, Erro> {
    let membro = sqlx::query_scalar("SELECT $2 IN (SELECT equipes_de($1))")
        .bind(usuario)
        .bind(equipe)
        .fetch_one(conexao)
        .await?;
    Ok(membro)
}

/// A equipe como o pedido a diz: o id que a tela escolheu, ou um nome.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Quem {
    Id(i64),
    Nome(String),
}

impl Quem {
    /// O nome digitado, se foi por nome: o que passa pelo sanitizador.
    pub fn digitado(&self) -> Option<&str> {
        match self {
            Quem::Id(_) => None,
            Quem::Nome(n) => Some(n),
        }
    }
}

/// Id e nome da equipe pedida.
pub async fn equipe_escolhida(
    estado: &Estado,
    m: &mut Mudanca,
    quem: &Quem,
) -> Result<(i64, String), Erro> {
    match quem {
        Quem::Id(id) => {
            let nome = sqlx::query_scalar("SELECT nome FROM equipes WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *m.tx)
                .await?
                .ok_or(Erro::Invalido("há equipe inexistente"))?;
            Ok((*id, nome))
        }
        Quem::Nome(n) => Ok((equipe_por_nome(estado, m, n).await?, n.trim().into())),
    }
}

/// A equipe com esse nome, ou vinculada a um grupo do AD com esse nome. Sem nenhuma, cria e
/// vincula, o que só um Administrador pode; sem o grupo no diretório, o vínculo fica pendente.
pub async fn equipe_por_nome(estado: &Estado, m: &mut Mudanca, nome: &str) -> Result<i64, Erro> {
    let nome = nome.trim();
    nome_valido(nome)?;
    // A equipe com o próprio nome vale, a menos que o grupo do AD homônimo pertença a outra:
    // aí não dá para saber qual das duas a pessoa quis.
    let propria: Option<i64> =
        sqlx::query_scalar("SELECT id FROM equipes WHERE lower(nome) = lower($1)")
            .bind(nome)
            .fetch_optional(&mut *m.tx)
            .await?;
    let pelo_grupo: Vec<i64> =
        sqlx::query_scalar("SELECT equipe_id FROM equipe_ad WHERE lower(nome) = lower($1)")
            .bind(nome)
            .fetch_all(&mut *m.tx)
            .await?;
    let achada = match (propria, pelo_grupo.as_slice()) {
        (Some(e), g) if g.is_empty() || g.contains(&e) => Some(e),
        (None, [e]) => Some(*e),
        (None, []) => None,
        _ => {
            return Err(Erro::Invalido(
                "esse nome vale para duas equipes; escolha a equipe em Quem acessa",
            ));
        }
    };
    if let Some(id) = achada {
        return Ok(id);
    }
    if !m.ator.administrador {
        return Err(Erro::Invalido(
            "não há equipe com esse nome; um Administrador precisa criá-la",
        ));
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO equipes (nome) VALUES ($1) RETURNING id")
        .bind(nome)
        .fetch_one(&mut *m.tx)
        .await
        .map_err(repetido)?;
    let grupo = match &estado.cfg.diretorio {
        Some(d) => d.grupo(nome).await.ok().flatten(),
        None => None,
    };
    if estado.cfg.diretorio.is_some() {
        sqlx::query(
            "INSERT INTO equipe_ad (equipe_id, nome, guid, local) VALUES ($1, $2, $3::uuid, $4)",
        )
        .bind(id)
        .bind(nome)
        .bind(grupo.as_ref().map(|g| &g.guid))
        .bind(grupo.as_ref().map(|g| &g.local))
        .execute(&mut *m.tx)
        .await?;
    }
    // Sem AD não há vínculo que traga gente: quem cria entra e responde pela equipe, senão não
    // guardaria a senha na equipe que acabou de nomear. Com AD, os membros são os do grupo.
    if estado.cfg.diretorio.is_none() && !m.ator.emergencia {
        for tabela in ["equipe_membros", "equipe_responsaveis"] {
            sqlx::query(AssertSqlSafe(format!(
                "INSERT INTO {tabela} (equipe_id, usuario_id) VALUES ($1, $2)"
            )))
            .bind(id)
            .bind(m.ator.usuario)
            .execute(&mut *m.tx)
            .await?;
        }
    }
    crate::fila::auditar(
        &mut m.tx,
        m.ator.usuario,
        "equipe.criada",
        &format!("equipe:{id}"),
        json!({ "nome": nome, "grupo_ad": nome, "pendente": grupo.is_none() }),
    )
    .await?;
    Ok(id)
}

/// Quem lê, como as telas atuais escrevem: um nome de grupo, ou `None` (grupo de canais: todos;
/// canal: herda). Substitui a lista inteira, porque ser Administrador não mostra canal restrito.
pub async fn definir_leitores(
    estado: &Estado,
    m: &mut Mudanca,
    alvo: Alvo,
    quem: Option<&str>,
) -> Result<(), Erro> {
    let (grupo, canal) = alvo.colunas();
    let equipe = match quem {
        Some(nome) => Some(equipe_por_nome(estado, m, nome).await?),
        None => None,
    };
    sqlx::query("DELETE FROM acessos WHERE categoria_id = $1 OR canal_id = $2")
        .bind(grupo)
        .bind(canal)
        .execute(&mut *m.tx)
        .await?;
    if let Some(c) = canal {
        sqlx::query("UPDATE canais SET lista_propria = $2 WHERE id = $1")
            .bind(c)
            .bind(equipe.is_some())
            .execute(&mut *m.tx)
            .await?;
    }
    if equipe.is_some() || canal.is_none() {
        sqlx::query(
            "INSERT INTO acessos (categoria_id, canal_id, equipe_id, todos, nivel) VALUES ($1, $2, $3, $4, 2)",
        )
        .bind(grupo)
        .bind(canal)
        .bind(equipe)
        .bind(equipe.is_none())
        .execute(&mut *m.tx)
        .await?;
    }
    // Quem restringe continua gerenciando só se já ia enxergar pela equipe escolhida.
    let gerente = match equipe {
        _ if m.ator.emergencia => false,
        Some(e) => e_membro(&mut m.tx, m.ator.usuario, e).await?,
        None => canal.is_none(),
    };
    if gerente {
        sqlx::query(
            "INSERT INTO acessos (categoria_id, canal_id, usuario_id, nivel) VALUES ($1, $2, $3, 3)",
        )
        .bind(grupo)
        .bind(canal)
        .bind(m.ator.usuario)
        .execute(&mut *m.tx)
        .await?;
    }
    Ok(())
}

type Efeito = (i64, String, String, i32);

/// O acesso de quem ainda vai entrar (usuário 0): o que "Todos os que entram" dá em cada canal.
/// Sem ele, abrir para todos numa instalação sem outras contas passaria sem aviso.
const DE_TODOS: &str = "SELECT 0::bigint, 'canal', c.id::text,
    (CASE WHEN c.lista_propria THEN least(g.nivel, x.nivel) ELSE g.nivel END)::int
  FROM canais c JOIN categorias k ON k.id = c.categoria_id AND k.apagada_em IS NULL
  JOIN acessos g ON g.categoria_id = coalesce(k.pai_id, k.id) AND g.todos
  LEFT JOIN acessos x ON x.canal_id = c.id AND x.todos
  WHERE NOT c.lista_propria OR x.nivel IS NOT NULL
  UNION ALL SELECT 0, 'grupo', k.id::text, a.nivel::int FROM categorias k
  JOIN acessos a ON a.categoria_id = coalesce(k.pai_id, k.id) AND a.todos
  WHERE k.apagada_em IS NULL";

/// Deixa a transação descartável no pior caso: responsável de equipe conta como membro, porque
/// pode se incluir quando quiser, e conferência do AD vencida conta como em dia, porque volta.
async fn potencial(conexao: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE usuarios SET conferido_em = now() WHERE tipo = 'pessoa'")
        .execute(&mut *conexao)
        .await?;
    sqlx::query(
        "INSERT INTO equipe_membros (equipe_id, usuario_id)
         SELECT equipe_id, usuario_id FROM equipe_responsaveis ON CONFLICT DO NOTHING",
    )
    .execute(conexao)
    .await?;
    Ok(())
}

/// Acesso potencial de cada pessoa.
pub(crate) async fn fotografar(conexao: &mut PgConnection) -> Result<BTreeSet<Efeito>, Erro> {
    let mut sp = conexao.begin().await?;
    potencial(&mut sp).await?;
    let linhas: Vec<Efeito> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH p AS MATERIALIZED (
           SELECT array_agg(id) AS ids FROM usuarios WHERE ativo AND NOT emergencia AND NOT ia)
         SELECT c.usuario_id, 'canal', c.canal_id::text, c.nivel::int
         FROM p, canais_dos(p.ids) c WHERE c.nivel > 0
         UNION ALL SELECT g.usuario_id, 'grupo', g.categoria_id::text, g.nivel::int
         FROM p, grupos_dos(p.ids) g WHERE g.nivel > 0
         UNION ALL SELECT u, 'poder', x, 1 FROM p, unnest(p.ids) u, unnest(poderes_de(u)) x
         UNION ALL SELECT s.usuario_id, 'segredo', s.segredo_id, 1 FROM p, segredos_dos(p.ids) s
         UNION ALL {DE_TODOS}"
    )))
    .fetch_all(&mut *sp)
    .await?;
    sp.rollback().await?;
    Ok(linhas.into_iter().collect())
}

/// Quem passa a ver e quem deixa de ver o que sai do canal `de` para o canal `para`.
pub(crate) async fn publico_do_movimento(
    conexao: &mut PgConnection,
    de: i64,
    para: i64,
) -> Result<(BTreeSet<Efeito>, BTreeSet<Efeito>), Erro> {
    let mut sp = conexao.begin().await?;
    potencial(&mut sp).await?;
    let linhas: Vec<(i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT c.usuario_id, c.canal_id
         FROM canais_dos(ARRAY(SELECT id FROM usuarios WHERE ativo AND NOT emergencia AND NOT ia)) c
         WHERE c.nivel > 0 AND c.canal_id IN ($1, $2)
         UNION ALL SELECT t.usuario, t.alvo::bigint FROM ({DE_TODOS}) t (usuario, tipo, alvo, nivel)
         WHERE t.tipo = 'canal' AND t.alvo::bigint IN ($1, $2)"
    )))
    .bind(de)
    .bind(para)
    .fetch_all(&mut *sp)
    .await?;
    sp.rollback().await?;
    let vem = |canal: i64| -> BTreeSet<i64> {
        let do_canal = linhas.iter().filter(|l| l.1 == canal);
        do_canal.map(|l| l.0).collect()
    };
    let (antes, depois) = (vem(de), vem(para));
    // Quem vê os dois lados não muda; o resto aparece como canal de destino ganho ou perdido.
    let como = |quem: &BTreeSet<i64>, canal: i64| -> BTreeSet<Efeito> {
        let de_cada = |u: &i64| (*u, "canal".to_string(), canal.to_string(), 1);
        quem.iter().map(de_cada).collect()
    };
    let perdem = antes.difference(&depois).copied().collect();
    let ganham = depois.difference(&antes).copied().collect();
    Ok((como(&perdem, de), como(&ganham, para)))
}

/// Quem ganha e quem perde. Devolve o que quem pede pode ver, se o efeito inteiro é vazio e o
/// código dele inteiro, inclusive do que fica oculto.
pub(crate) async fn previa(
    conexao: &mut PgConnection,
    chave: &[u8],
    ator: &Visao,
    antes: &BTreeSet<Efeito>,
    depois: &BTreeSet<Efeito>,
    contexto: &str,
    novo: &str,
) -> Result<(Value, bool, String), Erro> {
    let nomes: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT 'pessoa', id::text, nome FROM usuarios
         UNION ALL SELECT 'pessoa', '0', 'Quem ainda vai entrar'
         UNION ALL SELECT 'canal', id::text, '#' || nome FROM canais
         UNION ALL SELECT 'grupo', id::text, nome FROM categorias
         UNION ALL SELECT 'segredo', id, rotulo FROM segredos
         UNION ALL SELECT t, '0', $1 FROM unnest(ARRAY['canal', 'grupo']) t",
    )
    .bind(novo)
    .fetch_all(conexao)
    .await?;
    let nomes: HashMap<(&str, &str), &str> = nomes
        .iter()
        .map(|(t, id, n)| ((t.as_str(), id.as_str()), n.as_str()))
        .collect();
    let nome = |tipo: &str, id: &str| nomes.get(&(tipo, id)).copied().unwrap_or(id).to_string();
    // Alvo 0 é o que este pedido está criando: quem cria vê quem passa a vê-lo.
    let visivel = |tipo: &str, alvo: &str| match tipo {
        _ if alvo == "0" => true,
        "canal" => ator.canais.iter().any(|c| c.to_string() == alvo),
        "grupo" => ator.categorias.iter().any(|c| c.to_string() == alvo),
        "segredo" => ator.segredos.iter().any(|s| s == alvo),
        _ => true,
    };
    let ganha: Vec<&Efeito> = depois.difference(antes).collect();
    let perde: Vec<&Efeito> = antes.difference(depois).collect();
    let vazio = ganha.is_empty() && perde.is_empty();
    // O autor entra no código: a confirmação de uma pessoa não serve para outra.
    let tudo = json!([ator.usuario, contexto, ganha, perde]).to_string();
    let codigo = sanitizador::assinar(chave, &tudo);
    let mut ocultos = false;
    let mut itens = |de: &[&Efeito]| -> Vec<Value> {
        let mut saida = Vec::new();
        for (u, tipo, alvo, nivel) in de.iter().copied() {
            if !visivel(tipo, alvo) {
                ocultos = true;
                continue;
            }
            saida.push(
                json!({ "usuario": u, "pessoa": nome("pessoa", &u.to_string()),
                "tipo": tipo, "alvo": alvo, "nome": nome(tipo, alvo), "nivel": nivel }),
            );
        }
        saida
    };
    let (ganha, perde) = (itens(&ganha), itens(&perde));
    let efeito = json!({ "ganha": ganha, "perde": perde, "ocultos": ocultos });
    Ok((efeito, vazio, codigo))
}

/// O que cada equipe alcança, com o que o autor não vê só contado no código e em `ocultos`.
async fn alcance(m: &mut Mudanca, equipe: i64) -> Result<(Vec<Value>, bool, String), Erro> {
    let linhas: Vec<(String, String, String, i32)> = sqlx::query_as(
        "SELECT 'grupo', g.id::text, g.nome, a.nivel::int FROM acessos a
           JOIN categorias g ON coalesce(g.pai_id, g.id) = a.categoria_id
           WHERE a.equipe_id = $1 AND g.apagada_em IS NULL
         UNION ALL SELECT 'canal', c.id::text, '#' || c.nome, a.nivel::int FROM acessos a
           JOIN canais c ON c.id = a.canal_id
           WHERE a.equipe_id = $1 AND NOT canal_apagado(c.id)
         UNION ALL SELECT 'segredo', s.id, s.rotulo, 1 FROM reveladores r
           JOIN segredos s ON s.id = r.segredo_id
           WHERE r.equipe_id = $1 AND NOT canal_apagado(s.canal_id)
         UNION ALL SELECT 'papel', p.id::text, p.nome, 1 FROM atribuicoes t
           JOIN papeis p ON p.id = t.papel_id WHERE t.equipe_id = $1
         ORDER BY 1, 2",
    )
    .bind(equipe)
    .fetch_all(&mut *m.tx)
    .await?;
    let inteiro = json!(linhas).to_string();
    let v = &m.ator;
    let total = linhas.len();
    let visiveis: Vec<Value> = linhas
        .into_iter()
        .filter(|(tipo, alvo, ..)| match tipo.as_str() {
            "canal" => v.canais.iter().any(|c| c.to_string() == *alvo),
            "grupo" => v.categorias.iter().any(|c| c.to_string() == *alvo),
            "segredo" => v.segredos.contains(alvo),
            _ => true,
        })
        .map(|(tipo, _, nome, nivel)| json!({ "tipo": tipo, "nome": nome, "nivel": nivel }))
        .collect();
    let ocultos = visiveis.len() < total;
    Ok((visiveis, ocultos, inteiro))
}

/// Como `conferir` decide: o que vale do pedido além de quem ganha e quem perde.
#[derive(Default)]
pub(crate) struct Exigencia<'a> {
    /// O código que quem pede devolveu.
    pub visto: Option<&'a str>,
    /// Vínculo novo do AD: confirma mesmo sem efeito em ninguém, dizendo o que a equipe alcança.
    pub vinculo: Option<i64>,
    /// O que o pedido está criando (tipo, id, nome): o id muda a cada tentativa e não entra no
    /// código.
    pub novo: Option<(&'static str, i64, &'a str)>,
    /// Equipe que ganhou gente (membro, responsável ou grupo do AD): avisa em cada segredo que ela
    /// revela. Some junto se o pedido só devolver a prévia.
    pub revelam: Option<(i64, Vec<i64>)>,
}

/// Entradas de leitura da lista efetiva de cada canal marcado.
pub(crate) async fn listas_ia(conexao: &mut PgConnection) -> Result<Vec<(i64, String)>, Erro> {
    Ok(sqlx::query_as(
        "SELECT c.id, CASE WHEN a.todos THEN 'todos'
                          WHEN a.equipe_id IS NOT NULL THEN 'equipe:' || a.equipe_id
                          ELSE 'pessoa:' || a.usuario_id END
         FROM ia_canais i JOIN canais c ON c.id = i.canal_id
         JOIN categorias g ON g.id = c.categoria_id AND g.apagada_em IS NULL
         JOIN acessos a ON (c.lista_propria AND a.canal_id = c.id)
                       OR (NOT c.lista_propria AND a.categoria_id = coalesce(g.pai_id, g.id))
         WHERE a.nivel > 0",
    )
    .fetch_all(conexao)
    .await?)
}

/// Segue se quem pede já viu exatamente este efeito; senão devolve a prévia, sem gravar nada.
/// Mudança sem efeito em ninguém segue direto.
pub(crate) async fn conferir(
    estado: &Estado,
    m: &mut Mudanca,
    antes: BTreeSet<Efeito>,
    contexto: &str,
    exigencia: Exigencia<'_>,
) -> Result<(), Erro> {
    m.conferir_travas().await?;
    let mut depois = fotografar(&mut m.tx).await?;
    let mut restritos = Vec::new();
    if !m.listas_ia.is_empty() {
        let depois: BTreeSet<_> = listas_ia(&mut m.tx).await?.into_iter().collect();
        restritos.extend(m.listas_ia.iter().filter_map(|(canal, entrada)| {
            (!depois.contains(&(*canal, "todos".into()))
                && !depois.contains(&(*canal, entrada.clone())))
            .then_some(*canal)
        }));
    }
    let retirados: Vec<i64> = if restritos.is_empty() {
        Vec::new()
    } else {
        sqlx::query_scalar("DELETE FROM ia_canais WHERE canal_id = ANY($1) RETURNING canal_id")
            .bind(restritos)
            .fetch_all(&mut *m.tx)
            .await?
    };
    let mut retirados = retirados;
    retirados.sort_unstable();
    let mut nome = "";
    if let Some((tipo, id, novo)) = exigencia.novo {
        let id = id.to_string();
        let proprio = |e: Efeito| match e.1 == tipo && e.2 == id {
            true => (e.0, e.1, "0".to_string(), e.3),
            false => e,
        };
        depois = depois.into_iter().map(proprio).collect();
        nome = novo;
    }
    // Só depois das fotografias: antes, elas travariam linhas de pessoa com a auditoria na mão.
    if let Some((equipe, pessoas)) = &exigencia.revelam {
        sqlx::query(
            "SELECT auditar($2, 'segredo.novo_revelador', 'segredo:' || r.segredo_id,
                    jsonb_build_object('equipe', $1, 'pessoas', $3::bigint[]))
             FROM reveladores r WHERE r.equipe_id = $1",
        )
        .bind(equipe)
        .bind(m.ator.usuario)
        .bind(pessoas)
        .execute(&mut *m.tx)
        .await?;
    }
    let alcance = match exigencia.vinculo {
        Some(equipe) => Some(alcance(m, equipe).await?),
        None => None,
    };
    let contexto = match &alcance {
        Some((.., inteiro)) => format!("{contexto}{inteiro}"),
        None => contexto.to_string(),
    };
    let contexto = format!("{contexto}{retirados:?}");
    let chave = &estado.cfg.chave_hmac;
    let (mut efeito, vazio, codigo) =
        previa(&mut m.tx, chave, &m.ator, &antes, &depois, &contexto, nome).await?;
    if (vazio && alcance.is_none() && retirados.is_empty())
        || exigencia.visto == Some(codigo.as_str())
    {
        return Ok(());
    }
    if let Some((itens, ocultos, _)) = alcance {
        efeito["alcanca"] = itens.into();
        if ocultos {
            efeito["ocultos"] = true.into();
        }
    }
    if !retirados.is_empty() {
        efeito["ia_retirados"] = retirados.len().into();
    }
    efeito["previa"] = codigo.into();
    Err(Erro::Previa(efeito))
}

/// `conferir` e grava.
pub(crate) async fn concluir(
    estado: &Estado,
    mut m: Mudanca,
    antes: BTreeSet<Efeito>,
    codigo_visto: Option<&str>,
    acao: &str,
    objeto: String,
    detalhes: Value,
) -> Result<(), Erro> {
    let contexto = format!("{objeto}{acao}{detalhes}");
    let exigencia = Exigencia {
        visto: codigo_visto,
        ..Exigencia::default()
    };
    conferir(estado, &mut m, antes, &contexto, exigencia).await?;
    m.fechar(acao, objeto, detalhes).await
}

// ---------------------------------------------------------------------------------------------
// Contas locais

fn senha_aleatoria() -> Result<(String, String), Erro> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| Erro::Interno(e.to_string()))?;
    let senha: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let hash = sessao::hash_senha(&senha).map_err(Erro::Interno)?;
    Ok((senha, hash))
}

async fn gravar_senha_inicial(
    conexao: &mut PgConnection,
    usuario: i64,
    hash: &str,
    refeita_por: Option<i64>,
) -> Result<(), Erro> {
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO senhas_contas (usuario_id, hash, vence_em, refeita_por)
         VALUES ($1, $2, now() + interval '{VALIDADE_DA_SENHA_INICIAL}', $3)
         ON CONFLICT (usuario_id) DO UPDATE SET hash = excluded.hash, vence_em = excluded.vence_em,
           refeita_por = excluded.refeita_por, trocada_em = now()"
    )))
    .bind(usuario)
    .bind(hash)
    .bind(refeita_por)
    .execute(conexao)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Conta {
    login: String,
    nome: String,
}

/// Cria conta local. A senha inicial aparece só nesta resposta, vence em 72 h e só serve para
/// escolher outra.
pub async fn criar_conta(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(c): Corpo<Conta>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    confirmada(&eu)?;
    let login = c.login.trim();
    nome_valido(&c.nome)?;
    if login.is_empty() || login.len() > 128 {
        return Err(Erro::Invalido("login vazio ou longo demais"));
    }
    sanitizar(
        &estado,
        eu.sessao.usuario,
        &[("login", login), ("nome", &c.nome)],
    )
    .await?;
    let emergencia = estado.cfg.local.as_ref().map(|l| l.login.to_lowercase());
    if emergencia.as_deref() == Some(&login.to_lowercase()) {
        return Err(Erro::Invalido("já existe com esse nome"));
    }
    let (senha, hash) = senha_aleatoria()?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    m.ator.exigir("pessoas")?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO usuarios (login, nome, tipo) VALUES ($1, $2, 'local') RETURNING id",
    )
    .bind(login)
    .bind(c.nome.trim())
    .fetch_one(&mut *m.tx)
    .await
    .map_err(repetido)?;
    gravar_senha_inicial(&mut m.tx, id, &hash, None).await?;
    m.fechar(
        "conta.criada",
        format!("usuario:{id}"),
        json!({ "login": login }),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "senha_inicial": senha })),
    ))
}

/// Login de uma conta local comum; emergência e conta do AD são 404.
async fn conta_comum(conexao: &mut PgConnection, id: i64) -> Result<String, Erro> {
    sqlx::query_scalar(
        "SELECT login FROM usuarios WHERE id = $1 AND tipo = 'local' AND NOT emergencia",
    )
    .bind(id)
    .fetch_optional(conexao)
    .await?
    .ok_or(Erro::NaoEncontrado)
}

/// Refaz a senha de outra pessoa: só Administrador, porque dá para entrar no lugar dela.
pub async fn refazer_senha(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Erro> {
    confirmada(&eu)?;
    let (senha, hash) = senha_aleatoria()?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    if !m.ator.administrador {
        return Err(Erro::Proibido);
    }
    conta_comum(&mut m.tx, id).await?;
    gravar_senha_inicial(&mut m.tx, id, &hash, Some(eu.sessao.usuario)).await?;
    m.fechar("conta.senha_refeita", format!("usuario:{id}"), json!({}))
        .await?;
    sessao::derrubar(&estado, id);
    Ok(Json(json!({ "senha_inicial": senha })))
}

#[derive(Deserialize)]
pub struct Ativacao {
    ativa: bool,
}

pub async fn ativar_conta(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(a): Corpo<Ativacao>,
) -> Result<StatusCode, Erro> {
    confirmada(&eu)?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    m.ator.exigir("pessoas")?;
    conta_comum(&mut m.tx, id).await?;
    let com_papel: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM atribuicoes t WHERE t.usuario_id = $1 OR t.equipe_id IN (
           SELECT equipe_id FROM equipe_membros WHERE usuario_id = $1))",
    )
    .bind(id)
    .fetch_one(&mut *m.tx)
    .await?;
    if com_papel && !m.ator.administrador {
        return Err(Erro::Proibido);
    }
    m.dispensa_gerente = true;
    sqlx::query("SELECT definir_usuario_ativo($1, $2, 'pela tela')")
        .bind(id)
        .bind(a.ativa)
        .execute(&mut *m.tx)
        .await?;
    let acao = if a.ativa {
        "conta.ativada"
    } else {
        "conta.desativada"
    };
    m.fechar(acao, format!("usuario:{id}"), json!({})).await?;
    if !a.ativa {
        sessao::derrubar(&estado, id);
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Equipes

/// O retrato de uma equipe, para a lista e para o "antes" da auditoria.
const EQUIPE: &str = "jsonb_build_object('id', e.id, 'nome', e.nome,
    'membros', ARRAY(SELECT usuario_id FROM equipe_membros WHERE equipe_id = e.id ORDER BY 1),
    'responsaveis', ARRAY(SELECT usuario_id FROM equipe_responsaveis WHERE equipe_id = e.id ORDER BY 1),
    'pelo_ad', ARRAY(SELECT u.id FROM usuarios u JOIN equipe_ad a ON a.equipe_id = e.id
                     AND a.guid = ANY (u.grupos_ad) WHERE u.ativo AND ad_fresco(u) ORDER BY 1),
    'grupos_ad', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                    'nome', a.nome, 'pendente', a.guid IS NULL, 'local', a.local) ORDER BY a.nome), '[]')
                  FROM equipe_ad a WHERE a.equipe_id = e.id),
    'papeis', ARRAY(SELECT p.nome FROM atribuicoes t JOIN papeis p ON p.id = t.papel_id
                    WHERE t.equipe_id = e.id ORDER BY 1))";

/// Todas as equipes; membros e vínculos só para quem administra pessoas ou responde por ela.
pub async fn equipes(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let itens: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT coalesce(jsonb_agg(CASE WHEN $1 OR EXISTS (SELECT FROM equipe_responsaveis r
                    WHERE r.equipe_id = e.id AND r.usuario_id = $2)
                THEN {EQUIPE} ELSE jsonb_build_object('id', e.id, 'nome', e.nome,
                    'responsaveis', ARRAY(SELECT usuario_id FROM equipe_responsaveis WHERE equipe_id = e.id ORDER BY 1))
                END || jsonb_build_object('minha', e.id IN (SELECT equipes_de($2)))
                ORDER BY lower(e.nome)), '[]') FROM equipes e"
    )))
    .bind(v.administrador || v.pode("pessoas"))
    .bind(v.usuario)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

/// Nome de equipe não pode ser o de um grupo do AD vinculado a outra.
async fn nome_livre(conexao: &mut PgConnection, nome: &str, de: Option<i64>) -> Result<(), Erro> {
    let de_grupo: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM equipe_ad
         WHERE lower(nome) = lower($1) AND equipe_id IS DISTINCT FROM $2)",
    )
    .bind(nome)
    .bind(de)
    .fetch_one(conexao)
    .await?;
    if de_grupo {
        return Err(Erro::Invalido("já existe com esse nome"));
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct NovaEquipe {
    nome: String,
}

/// Cria equipe; quem cria responde por ela.
pub async fn criar_equipe(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(n): Corpo<NovaEquipe>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    confirmada(&eu)?;
    nome_valido(&n.nome)?;
    sanitizar(&estado, eu.sessao.usuario, &[("nome", &n.nome)]).await?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    m.ator.exigir("pessoas")?;
    nome_livre(&mut m.tx, n.nome.trim(), None).await?;
    let id: i64 = sqlx::query_scalar("INSERT INTO equipes (nome) VALUES ($1) RETURNING id")
        .bind(n.nome.trim())
        .fetch_one(&mut *m.tx)
        .await
        .map_err(repetido)?;
    if !m.ator.emergencia {
        sqlx::query("INSERT INTO equipe_responsaveis (equipe_id, usuario_id) VALUES ($1, $2)")
            .bind(id)
            .bind(m.ator.usuario)
            .execute(&mut *m.tx)
            .await?;
    }
    m.fechar(
        "equipe.criada",
        format!("equipe:{id}"),
        json!({ "nome": n.nome.trim() }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
pub struct Equipe {
    /// Renomear: só o Administrador.
    nome: Option<String>,
    membros: Vec<i64>,
    responsaveis: Vec<i64>,
    /// Ausente: não mexe nos vínculos. Nome já vinculado mantém o identificador que tinha.
    grupos_ad: Option<Vec<String>>,
    /// Locais (DN) que a pessoa viu: vínculo novo ou pendente só se confirma com o dele aqui.
    #[serde(default)]
    locais: Vec<String>,
    previa: Option<String>,
}

pub async fn alterar_equipe(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(e): Corpo<Equipe>,
) -> Result<StatusCode, Erro> {
    confirmada(&eu)?;
    // O diretório responde fora da fila: uma consulta lenta não segura as outras mudanças.
    let mut grupos = Vec::new();
    for nome in e.grupos_ad.iter().flatten() {
        nome_valido(nome)?;
        let Some(d) = &estado.cfg.diretorio else {
            return Err(Erro::Invalido("vínculo indisponível nesta instalação"));
        };
        let achado = d
            .grupo(nome)
            .await
            .map_err(|_| Erro::Indisponivel("AD fora do ar"))?;
        let visto = achado.filter(|g| e.locais.contains(&g.local));
        grupos.push((nome.clone(), visto));
    }
    if let Some(nome) = &e.nome {
        nome_valido(nome)?;
        sanitizar(&estado, eu.sessao.usuario, &[("nome", nome)]).await?;
    }
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    let antes_equipe: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {EQUIPE} FROM equipes e WHERE e.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *m.tx)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    let lista = |chave: &str| -> Vec<i64> {
        let v = antes_equipe[chave].as_array();
        v.into_iter().flatten().filter_map(Value::as_i64).collect()
    };
    let protegida = antes_equipe["papeis"] != json!([]);
    let responde = lista("responsaveis").contains(&m.ator.usuario);
    let renomeia = e
        .nome
        .as_deref()
        .is_some_and(|n| antes_equipe["nome"] != n.trim());
    if !(m.ator.administrador || responde && !protegida && e.grupos_ad.is_none() && !renomeia) {
        return Err(Erro::Proibido);
    }
    if e.responsaveis.is_empty() && !m.ator.emergencia {
        return Err(Erro::Invalido("a equipe precisa de um responsável"));
    }
    // Quem já estava e foi desativado continua na lista; só quem entra é conferido.
    let novos: Vec<i64> = [(&e.membros, "membros"), (&e.responsaveis, "responsaveis")]
        .into_iter()
        .flat_map(|(ids, chave)| {
            let antes = lista(chave);
            ids.iter().copied().filter(move |i| !antes.contains(i))
        })
        .collect();
    conferir_pessoas(&mut m.tx, &novos).await?;

    let antes = fotografar(&mut m.tx).await?;
    if let Some(nome) = e.nome.as_deref().filter(|_| renomeia) {
        nome_livre(&mut m.tx, nome.trim(), Some(id)).await?;
        sqlx::query("UPDATE equipes SET nome = $2 WHERE id = $1")
            .bind(id)
            .bind(nome.trim())
            .execute(&mut *m.tx)
            .await
            .map_err(repetido)?;
    }
    for (tabela, ids) in [
        ("equipe_membros", &e.membros),
        ("equipe_responsaveis", &e.responsaveis),
    ] {
        sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {tabela} WHERE equipe_id = $1"
        )))
        .bind(id)
        .execute(&mut *m.tx)
        .await?;
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO {tabela} (equipe_id, usuario_id) SELECT $1, DISTINCT_ID FROM
             (SELECT DISTINCT unnest($2::bigint[]) AS DISTINCT_ID) x"
        )))
        .bind(id)
        .bind(ids)
        .execute(&mut *m.tx)
        .await?;
    }
    if e.grupos_ad.is_some() {
        let nomes: Vec<String> = grupos.iter().map(|g| g.0.to_lowercase()).collect();
        sqlx::query("DELETE FROM equipe_ad WHERE equipe_id = $1 AND lower(nome) <> ALL($2)")
            .bind(id)
            .bind(&nomes)
            .execute(&mut *m.tx)
            .await?;
        for (nome, achado) in &grupos {
            // Outra equipe com esse nome só se ela mesma vier do grupo (instalação convertida).
            let tomado: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM equipes e WHERE lower(e.nome) = lower($1) AND e.id <> $2
                   AND NOT EXISTS (SELECT FROM equipe_ad a
                     WHERE a.equipe_id = e.id AND lower(a.nome) = lower($1)))",
            )
            .bind(nome)
            .bind(id)
            .fetch_one(&mut *m.tx)
            .await?;
            if tomado {
                return Err(Erro::Invalido(
                    "há uma equipe com o nome desse grupo; renomeie a equipe ou vincule o grupo a ela",
                ));
            }
            // Vínculo feito nunca se refaz pelo nome: só o pendente recebe identificador.
            let feitas = sqlx::query(
                "UPDATE equipe_ad SET guid = coalesce(guid, $3::uuid), local = coalesce(local, $4)
                 WHERE equipe_id = $1 AND lower(nome) = lower($2)",
            )
            .bind(id)
            .bind(nome)
            .bind(achado.as_ref().map(|g| &g.guid))
            .bind(achado.as_ref().map(|g| &g.local))
            .execute(&mut *m.tx)
            .await?
            .rows_affected();
            if feitas == 0 {
                sqlx::query("INSERT INTO equipe_ad (equipe_id, nome, guid, local) VALUES ($1, $2, $3::uuid, $4)")
                    .bind(id)
                    .bind(nome)
                    .bind(achado.as_ref().map(|g| &g.guid))
                    .bind(achado.as_ref().map(|g| &g.local))
                    .execute(&mut *m.tx)
                    .await?;
            }
        }
    }
    let depois: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {EQUIPE} FROM equipes e WHERE e.id = $1"
    )))
    .bind(id)
    .fetch_one(&mut *m.tx)
    .await?;
    // Vínculo que passou a valer agora: novo já confirmado, ou pendente que foi confirmado.
    let valendo = |v: &Value| -> BTreeSet<String> {
        let vinculos = v["grupos_ad"].as_array().into_iter().flatten();
        vinculos
            .filter(|g| g["pendente"] == false)
            .filter_map(|g| g["nome"].as_str().map(str::to_lowercase))
            .collect()
    };
    let vinculo_novo = !valendo(&depois).is_subset(&valendo(&antes_equipe));
    // Quem entra numa equipe que revela fica registrado em cada segredo, para o responsável ver:
    // membro, responsável (pode se incluir) ou grupo do AD (entra quem estiver nele).
    let mut entrou = novos;
    entrou.sort_unstable();
    entrou.dedup();
    let detalhes = json!({ "antes": antes_equipe, "depois": depois });
    let objeto = format!("equipe:{id}");
    let contexto = format!("{objeto}equipe.alterada{detalhes}");
    let exigencia = Exigencia {
        visto: e.previa.as_deref(),
        vinculo: vinculo_novo.then_some(id),
        novo: None,
        revelam: (vinculo_novo || !entrou.is_empty()).then_some((id, entrou)),
    };
    conferir(&estado, &mut m, antes, &contexto, exigencia).await?;
    m.fechar("equipe.alterada", objeto, detalhes).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Apaga uma equipe que não dá acesso, não revela senha nem tem papel. Só o Administrador.
pub async fn apagar_equipe(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<StatusCode, Erro> {
    confirmada(&eu)?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    if !m.ator.administrador {
        return Err(Erro::Proibido);
    }
    let (nome, usada): (String, bool) = sqlx::query_as(
        "SELECT nome, EXISTS (SELECT FROM acessos WHERE equipe_id = e.id)
             OR EXISTS (SELECT FROM reveladores WHERE equipe_id = e.id)
             OR EXISTS (SELECT FROM atribuicoes WHERE equipe_id = e.id)
         FROM equipes e WHERE e.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *m.tx)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    if usada {
        return Err(Erro::Invalido(
            "a equipe é usada em acesso, senha ou papel, talvez num grupo apagado; tire antes",
        ));
    }
    for sql in [
        "DELETE FROM equipe_membros WHERE equipe_id = $1",
        "DELETE FROM equipe_responsaveis WHERE equipe_id = $1",
        "DELETE FROM equipe_ad WHERE equipe_id = $1",
        "DELETE FROM equipes WHERE id = $1",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *m.tx).await?;
    }
    let detalhes = json!({ "nome": nome });
    m.fechar("equipe.apagada", format!("equipe:{id}"), detalhes)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Papéis

const PAPEL: &str = "jsonb_build_object('id', p.id, 'nome', p.nome, 'poderes', p.poderes, 'fixo', p.fixo,
    'usuarios', ARRAY(SELECT usuario_id FROM atribuicoes WHERE papel_id = p.id AND usuario_id IS NOT NULL ORDER BY 1),
    'equipes', ARRAY(SELECT equipe_id FROM atribuicoes WHERE papel_id = p.id AND equipe_id IS NOT NULL ORDER BY 1))";

async fn so_administrador(estado: &Estado, eu: &Autenticado) -> Result<(), Erro> {
    let v = Visao::de(estado, &eu.sessao).await?;
    v.administrador.then_some(()).ok_or(Erro::Proibido)
}

pub async fn papeis(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Json<Value>, Erro> {
    so_administrador(&estado, &eu).await?;
    let itens: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT coalesce(jsonb_agg({PAPEL} ORDER BY p.id), '[]') FROM papeis p"
    )))
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(json!({ "itens": itens })))
}

#[derive(Deserialize)]
pub struct Papel {
    nome: String,
    poderes: Vec<String>,
    #[serde(default)]
    usuarios: Vec<i64>,
    #[serde(default)]
    equipes: Vec<i64>,
    previa: Option<String>,
}

fn poderes_validos(poderes: &[String]) -> Result<(), Erro> {
    const TODOS: [&str; 5] = ["pessoas", "canais", "espaco_ia", "auditoria", "agentes"];
    poderes
        .iter()
        .all(|p| TODOS.contains(&p.as_str()))
        .then_some(())
        .ok_or(Erro::Invalido("poder desconhecido"))
}

/// Cria um papel sem ninguém; quem o recebe entra por `alterar_papel`.
pub async fn criar_papel(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Corpo(p): Corpo<Papel>,
) -> Result<(StatusCode, Json<Value>), Erro> {
    confirmada(&eu)?;
    nome_valido(&p.nome)?;
    poderes_validos(&p.poderes)?;
    sanitizar(&estado, eu.sessao.usuario, &[("nome", &p.nome)]).await?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    if !m.ator.administrador {
        return Err(Erro::Proibido);
    }
    let id: i64 =
        sqlx::query_scalar("INSERT INTO papeis (nome, poderes) VALUES ($1, $2) RETURNING id")
            .bind(p.nome.trim())
            .bind(&p.poderes)
            .fetch_one(&mut *m.tx)
            .await
            .map_err(repetido)?;
    let detalhes = json!({ "nome": p.nome.trim(), "poderes": p.poderes });
    m.fechar("papel.criado", format!("papel:{id}"), detalhes)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

/// Nome, poderes e quem recebe. Nos prontos (Administrador e Membro) só muda quem recebe.
pub async fn alterar_papel(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(p): Corpo<Papel>,
) -> Result<StatusCode, Erro> {
    confirmada(&eu)?;
    nome_valido(&p.nome)?;
    poderes_validos(&p.poderes)?;
    sanitizar(&estado, eu.sessao.usuario, &[("nome", &p.nome)]).await?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    if !m.ator.administrador {
        return Err(Erro::Proibido);
    }
    let antes_papel: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {PAPEL} FROM papeis p WHERE p.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *m.tx)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    conferir_pessoas(&mut m.tx, &p.usuarios).await?;
    conferir_equipes(&mut m.tx, &p.equipes).await?;
    let antes = fotografar(&mut m.tx).await?;
    if antes_papel["fixo"] == true {
        let poderes: BTreeSet<&str> = p.poderes.iter().map(String::as_str).collect();
        let atuais: BTreeSet<&str> = antes_papel["poderes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if antes_papel["nome"] != p.nome.trim() || poderes != atuais {
            return Err(Erro::Invalido(
                "papel pronto não muda de nome nem de poderes",
            ));
        }
    } else {
        sqlx::query("UPDATE papeis SET nome = $2, poderes = $3 WHERE id = $1")
            .bind(id)
            .bind(p.nome.trim())
            .bind(&p.poderes)
            .execute(&mut *m.tx)
            .await
            .map_err(repetido)?;
    }
    sqlx::query("DELETE FROM atribuicoes WHERE papel_id = $1")
        .bind(id)
        .execute(&mut *m.tx)
        .await?;
    sqlx::query(
        "INSERT INTO atribuicoes (papel_id, usuario_id, equipe_id)
         SELECT $1, u, NULL::bigint FROM (SELECT DISTINCT unnest($2::bigint[]) AS u) a
         UNION ALL SELECT $1, NULL, e FROM (SELECT DISTINCT unnest($3::bigint[]) AS e) b",
    )
    .bind(id)
    .bind(&p.usuarios)
    .bind(&p.equipes)
    .execute(&mut *m.tx)
    .await?;
    let depois: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {PAPEL} FROM papeis p WHERE p.id = $1"
    )))
    .bind(id)
    .fetch_one(&mut *m.tx)
    .await?;
    let detalhes = json!({ "antes": antes_papel, "depois": depois });
    let visto = p.previa.as_deref();
    concluir(
        &estado,
        m,
        antes,
        visto,
        "papel.alterado",
        format!("papel:{id}"),
        detalhes,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Acesso a grupos e canais

/// 404 se a pessoa não vê; 403 se vê e não gerencia.
fn exigir_gerencia(v: &Visao, alvo: Alvo) -> Result<(), Erro> {
    let (ve, gerencia, id) = match alvo {
        Alvo::Grupo(g) => (&v.categorias, &v.gerencia_grupos, g),
        Alvo::Canal(c) => (&v.canais, &v.gerencia, c),
    };
    if !ve.contains(&id) {
        return Err(Erro::NaoEncontrado);
    }
    gerencia.contains(&id).then_some(()).ok_or(Erro::Proibido)
}

async fn lista(conexao: &mut PgConnection, alvo: Alvo) -> Result<Value, Erro> {
    let (grupo, canal) = alvo.colunas();
    let v = sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'propria', coalesce((SELECT lista_propria FROM canais WHERE id = $2), true),
           'itens', (SELECT coalesce(jsonb_agg(jsonb_strip_nulls(jsonb_build_object(
                 'usuario', a.usuario_id, 'equipe', a.equipe_id, 'todos', nullif(a.todos, false),
                 'nivel', a.nivel, 'nome', coalesce(e.nome, u.nome)))
               ORDER BY a.todos DESC, a.equipe_id, a.usuario_id), '[]')
             FROM acessos a LEFT JOIN equipes e ON e.id = a.equipe_id
             LEFT JOIN usuarios u ON u.id = a.usuario_id
             WHERE a.categoria_id = coalesce((SELECT pai_id FROM categorias WHERE id = $1), $1)
                OR a.canal_id = $2))",
    )
    .bind(grupo)
    .bind(canal)
    .fetch_one(conexao)
    .await?;
    Ok(v)
}

async fn ver_lista(estado: &Estado, eu: &Autenticado, alvo: Alvo) -> Result<Json<Value>, Erro> {
    let v = Visao::de(estado, &eu.sessao).await?;
    exigir_gerencia(&v, alvo)?;
    let mut conexao = estado.cfg.pool.acquire().await?;
    Ok(Json(lista(&mut conexao, alvo).await?))
}

pub async fn acessos_do_grupo(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Erro> {
    ver_lista(&estado, &eu, Alvo::Grupo(id)).await
}

pub async fn acessos_do_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Erro> {
    ver_lista(&estado, &eu, Alvo::Canal(id)).await
}

#[derive(Deserialize)]
pub struct Item {
    usuario: Option<i64>,
    equipe: Option<i64>,
    #[serde(default)]
    todos: bool,
    nivel: i16,
}

#[derive(Deserialize)]
pub struct Lista {
    /// Só no canal: `false` volta a herdar do grupo.
    propria: Option<bool>,
    itens: Vec<Item>,
    previa: Option<String>,
}

async fn mudar_lista(estado: &Estado, eu: &Autenticado, alvo: Alvo, l: Lista) -> Result<(), Erro> {
    confirmada(eu)?;
    for i in &l.itens {
        let sujeitos = i.usuario.is_some() as u8 + i.equipe.is_some() as u8 + i.todos as u8;
        if sujeitos != 1 || !(1..=3).contains(&i.nivel) {
            return Err(Erro::Invalido(
                "cada linha é uma pessoa, uma equipe ou todos, com nível 1, 2 ou 3",
            ));
        }
    }
    let (grupo, canal) = alvo.colunas();
    let propria = l.propria.unwrap_or(true);
    if canal.is_none() && !propria {
        return Err(Erro::Invalido("grupo de canais não herda"));
    }
    if !propria && !l.itens.is_empty() {
        return Err(Erro::Invalido("canal que herda não tem lista"));
    }
    let mut m = Mudanca::permissao(estado, eu).await?;
    exigir_gerencia(&m.ator, alvo)?;
    let subgrupo: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM categorias WHERE id = $1 AND pai_id IS NOT NULL)",
    )
    .bind(grupo)
    .fetch_one(&mut *m.tx)
    .await?;
    if subgrupo {
        return Err(Erro::Invalido(
            "o acesso do subgrupo é o do grupo de cima: mude lá",
        ));
    }
    let da_ia: bool = sqlx::query_scalar(
        "SELECT g.espaco = 'ia' FROM categorias g LEFT JOIN canais c ON c.categoria_id = g.id
         WHERE g.id = $1 OR c.id = $2 LIMIT 1",
    )
    .bind(grupo)
    .bind(canal)
    .fetch_one(&mut *m.tx)
    .await?;
    if da_ia {
        return Err(Erro::Invalido("o espaço IA não tem lista de acesso"));
    }
    let pessoas: Vec<i64> = l.itens.iter().filter_map(|i| i.usuario).collect();
    let de_equipes: Vec<i64> = l.itens.iter().filter_map(|i| i.equipe).collect();
    conferir_pessoas(&mut m.tx, &pessoas).await?;
    conferir_equipes(&mut m.tx, &de_equipes).await?;
    let antes_lista = lista(&mut m.tx, alvo).await?;
    m.listas_ia = listas_ia(&mut m.tx).await?;
    let antes = fotografar(&mut m.tx).await?;
    if let Some(c) = canal {
        sqlx::query("UPDATE canais SET lista_propria = $2 WHERE id = $1")
            .bind(c)
            .bind(propria)
            .execute(&mut *m.tx)
            .await?;
    }
    sqlx::query("DELETE FROM acessos WHERE categoria_id = $1 OR canal_id = $2")
        .bind(grupo)
        .bind(canal)
        .execute(&mut *m.tx)
        .await?;
    for i in &l.itens {
        sqlx::query(
            "INSERT INTO acessos (categoria_id, canal_id, usuario_id, equipe_id, todos, nivel)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(grupo)
        .bind(canal)
        .bind(i.usuario)
        .bind(i.equipe)
        .bind(i.todos)
        .bind(i.nivel)
        .execute(&mut *m.tx)
        .await
        .map_err(repetido)?;
    }
    let detalhes = json!({ "antes": antes_lista, "depois": lista(&mut m.tx, alvo).await? });
    let visto = l.previa.as_deref();
    concluir(
        estado,
        m,
        antes,
        visto,
        "acesso.alterado",
        alvo.objeto(),
        detalhes,
    )
    .await
}

pub async fn mudar_acessos_do_grupo(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(l): Corpo<Lista>,
) -> Result<StatusCode, Erro> {
    mudar_lista(&estado, &eu, Alvo::Grupo(id), l).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn mudar_acessos_do_canal(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<i64>,
    Corpo(l): Corpo<Lista>,
) -> Result<StatusCode, Erro> {
    mudar_lista(&estado, &eu, Alvo::Canal(id), l).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Quem revela

const REVELADORES: &str = "SELECT jsonb_build_object('responsavel', s.responsavel_id,
    'usuarios', ARRAY(SELECT usuario_id FROM reveladores WHERE segredo_id = s.id AND usuario_id IS NOT NULL ORDER BY 1),
    'equipes', ARRAY(SELECT equipe_id FROM reveladores WHERE segredo_id = s.id AND equipe_id IS NOT NULL ORDER BY 1))
  FROM segredos s WHERE s.id = $1 AND NOT canal_apagado(s.canal_id)";

/// A lista de quem revela: para quem responde pelo segredo, o Administrador ou quem está nela.
pub async fn reveladores(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<Json<Value>, Erro> {
    let v = Visao::de(&estado, &eu.sessao).await?;
    let lista: Option<Value> = sqlx::query_scalar(REVELADORES)
        .bind(&id)
        .fetch_optional(&estado.cfg.pool)
        .await?;
    lista
        .filter(|l| v.administrador || v.segredos.contains(&id) || l["responsavel"] == v.usuario)
        .map(Json)
        .ok_or(Erro::NaoEncontrado)
}

#[derive(Deserialize)]
pub struct Reveladores {
    usuarios: Vec<i64>,
    equipes: Vec<i64>,
    /// Obrigatório para o Administrador que não responde pelo segredo.
    #[serde(default)]
    motivo: String,
    previa: Option<String>,
}

pub async fn mudar_reveladores(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
    Corpo(r): Corpo<Reveladores>,
) -> Result<StatusCode, Erro> {
    confirmada(&eu)?;
    sanitizar(&estado, eu.sessao.usuario, &[("motivo", &r.motivo)]).await?;
    let mut m = Mudanca::permissao(&estado, &eu).await?;
    let lista: Value = sqlx::query_scalar(REVELADORES)
        .bind(&id)
        .fetch_optional(&mut *m.tx)
        .await?
        .ok_or(Erro::NaoEncontrado)?;
    let responde = lista["responsavel"] == m.ator.usuario || m.ator.emergencia;
    if !responde {
        if !m.ator.administrador {
            return Err(if m.ator.segredos.contains(&id) {
                Erro::Proibido
            } else {
                Erro::NaoEncontrado
            });
        }
        if r.motivo.trim().is_empty() || r.motivo.len() > 1000 {
            return Err(Erro::Invalido("diga o motivo"));
        }
    }
    conferir_pessoas(&mut m.tx, &r.usuarios).await?;
    conferir_equipes(&mut m.tx, &r.equipes).await?;
    let antes = fotografar(&mut m.tx).await?;
    sqlx::query("DELETE FROM reveladores WHERE segredo_id = $1")
        .bind(&id)
        .execute(&mut *m.tx)
        .await?;
    sqlx::query(
        "INSERT INTO reveladores (segredo_id, usuario_id, equipe_id)
         SELECT $1, u, NULL::bigint FROM (SELECT DISTINCT unnest($2::bigint[]) AS u) a
         UNION ALL SELECT $1, NULL, e FROM (SELECT DISTINCT unnest($3::bigint[]) AS e) b",
    )
    .bind(&id)
    .bind(&r.usuarios)
    .bind(&r.equipes)
    .execute(&mut *m.tx)
    .await?;
    let depois: Value = sqlx::query_scalar(REVELADORES)
        .bind(&id)
        .fetch_one(&mut *m.tx)
        .await?;
    let mut detalhes = json!({ "antes": lista, "depois": depois });
    if !responde {
        detalhes["motivo"] = r.motivo.trim().into();
    }
    let visto = r.previa.as_deref();
    concluir(
        &estado,
        m,
        antes,
        visto,
        "segredo.reveladores",
        format!("segredo:{id}"),
        detalhes,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Na primeira subida, liga o grupo `LDAP_GRUPO_ADMIN` à equipe Administradores. O vínculo nasce
/// pendente: a emergência confirma qual é o grupo antes de ele valer.
pub async fn preparar_administradores(estado: &Estado) -> Result<(), sqlx::Error> {
    let grupo = &estado.cfg.grupo_admin;
    if grupo.is_empty() {
        return Ok(());
    }
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('permissoes'))")
        .execute(&mut *tx)
        .await?;
    // Uma vez na vida da instalação: reiniciar não devolve papel que alguém tirou.
    let ja: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM auditoria WHERE acao = 'equipe.administradores')",
    )
    .fetch_one(&mut *tx)
    .await?;
    if ja {
        return Ok(());
    }
    // Sempre equipe nova: reaproveitar pelo nome daria o papel a quem já está nela.
    let mut nome = "Administradores".to_string();
    let mut n = 1;
    let equipe: i64 = loop {
        let criada: Option<i64> = sqlx::query_scalar(
            "INSERT INTO equipes (nome) VALUES ($1) ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(&nome)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(id) = criada {
            break id;
        }
        n += 1;
        nome = format!("Administradores {n}");
    };
    sqlx::query("INSERT INTO equipe_ad (equipe_id, nome) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(equipe)
        .bind(grupo)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO atribuicoes (papel_id, equipe_id) SELECT id, $1 FROM papeis WHERE admin",
    )
    .bind(equipe)
    .execute(&mut *tx)
    .await?;
    // Quem administra hoje continua gerenciando os grupos abertos; os restritos, não.
    sqlx::query(
        "INSERT INTO acessos (categoria_id, equipe_id, nivel)
         SELECT categoria_id, $1, 3 FROM acessos a WHERE a.todos AND a.categoria_id IS NOT NULL
         ON CONFLICT DO NOTHING",
    )
    .bind(equipe)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT auditar(NULL, 'equipe.administradores', 'equipe:' || $1, $2)")
        .bind(equipe)
        .bind(json!({ "grupo_ad": grupo, "pendente": true }))
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}
