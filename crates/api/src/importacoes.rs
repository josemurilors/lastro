//! Importar livros pela tela (docs/importar-livros.md). A API não guarda o arquivo: manda ao
//! conversor, trata a resposta como texto de estranho e só grava a prévia já limpa.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use lastro_core::{ocultos, pacote as formato, secoes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::task::AbortHandle;

use crate::{
    Falha,
    acesso::Visao,
    anexos, canais,
    conversor::{self, Livro},
    documentos::tem_senha,
    erro::{Consulta, Corpo, Erro},
    estado::Estado,
    pacote::{self, Entrada, LivroLote, Lote, Opcoes, Pasta},
    sessao::Autenticado,
};

/// Conversões admitidas na instalação, contando a que está no conversor, e a soma dos arquivos.
const FILA: usize = 5;
const ESPERA: u64 = 500 * 1024 * 1024;
const POR_HORA: i64 = 20;
const RESPOSTA: usize = 64 * 1024 * 1024;
const CAPITULOS: usize = 1000;
/// O mesmo limite por informação da gravação do pacote.
const TEXTO: usize = 256 * 1024;
const MARCA: &str = "[linha retirada na importação, parecia senha ou chave]";
const FORA_DO_ESPERADO: &str = "a resposta do conversor veio fora do esperado";
const DESLIGADO: &str =
    "o conversor de livros não responde: ligue com docker compose --profile livros up -d";

/// Em memória: os arquivos só existem aqui, e reiniciar os perde (ver `retomar`).
#[derive(Default)]
pub(crate) struct Fila {
    vagas: Mutex<HashMap<String, Vaga>>,
    /// Um pedido por vez ao conversor: cancelar quem espera libera a memória na hora.
    vez: tokio::sync::Mutex<()>,
}

struct Vaga {
    autor: i64,
    bytes: u64,
    tarefa: Option<AbortHandle>,
}

/// A vaga se solta sozinha, termine a conversão como terminar.
struct Lugar(Arc<Estado>, String);

impl Drop for Lugar {
    fn drop(&mut self) {
        self.0.importacoes.vagas.lock().unwrap().remove(&self.1);
    }
}

fn reservar(estado: &Arc<Estado>, id: &str, autor: i64, bytes: u64) -> Result<Lugar, Erro> {
    let mut vagas = estado.importacoes.vagas.lock().unwrap();
    cabe(&vagas, autor, bytes)?;
    let tarefa = None;
    vagas.insert(
        id.into(),
        Vaga {
            autor,
            bytes,
            tarefa,
        },
    );
    Ok(Lugar(estado.clone(), id.into()))
}

fn cabe(vagas: &HashMap<String, Vaga>, autor: i64, bytes: u64) -> Result<(), Erro> {
    if vagas.values().any(|v| v.autor == autor) {
        return Err(Erro::Invalido("já há um envio seu em andamento"));
    }
    if vagas.len() >= FILA || vagas.values().map(|v| v.bytes).sum::<u64>() + bytes > ESPERA {
        return Err(Erro::Indisponivel(
            "a fila de conversão está cheia; tente em alguns minutos",
        ));
    }
    Ok(())
}

/// Só administrador, pela sessão da tela: token de pessoa ou de IA não passa.
async fn administrador(estado: &Estado, eu: &Autenticado) -> Result<i64, Erro> {
    if eu.sessao.token_id.is_some() || eu.sessao.escopos.is_some() {
        return Err(Erro::Proibido);
    }
    let v = Visao::de(estado, &eu.sessao).await?;
    if !v.administrador {
        return Err(Erro::Proibido);
    }
    v.exigir("espaco_ia")?;
    Ok(v.usuario)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn barrado(estado: &Estado, texto: &str) -> Result<Option<(usize, &'static str)>, Erro> {
    pacote::barrado(estado, texto)
        .await
        .map_err(|e| Erro::Interno(e.to_string()))
}

/// Uma linha de estranho (nome, título, aviso): sem controles e sem valor suspeito.
async fn linha(estado: &Estado, texto: &str) -> Result<Option<String>, Erro> {
    let limpo = conversor::quebrar_marcas(&conversor::titulo_limpo(texto));
    let escondido = ocultos::achar(&limpo.replace('\u{200b}', "")).is_ok_and(|a| !a.is_empty());
    let fica = !limpo.is_empty() && !escondido && barrado(estado, &limpo).await?.is_none();
    Ok(fica.then_some(limpo))
}

/// Linhas com `||valor||`. O conversor parte as barras; aqui se olha como eram.
fn escondidas(texto: &str) -> Vec<usize> {
    let texto = texto.replace('\u{200b}', "");
    let linha_de = |byte: usize| texto[..byte].matches('\n').count() + 1;
    match ocultos::achar(&texto) {
        Ok(achados) => achados.iter().map(|o| linha_de(o.inicio)).collect(),
        // Um `||` solto em algum lugar: confere linha a linha.
        Err(_) => texto
            .split('\n')
            .enumerate()
            .filter(|(_, l)| ocultos::achar(l).is_ok_and(|a| !a.is_empty()))
            .map(|(i, _)| i + 1)
            .collect(),
    }
}

#[derive(Serialize, Deserialize)]
struct Retirada {
    linha: usize,
    motivo: String,
}

/// Troca por um marcador cada linha com valor suspeito, sem mudar a numeração.
async fn retirar(estado: &Estado, texto: &str) -> Result<(String, Vec<Retirada>), Erro> {
    let mut linhas: Vec<String> = texto.split('\n').map(str::to_string).collect();
    let mut achadas = BTreeMap::new();
    for n in escondidas(texto) {
        achadas.insert(n, "senha entre || ||");
    }
    for n in formato::linhas_suspeitas(texto) {
        achadas.insert(n, "linha com cara de senha");
    }
    for &n in achadas.keys() {
        linhas[n - 1] = MARCA.into();
    }
    let mut voltas = 0;
    while let Some((n, motivo)) = barrado(estado, &linhas.join("\n")).await? {
        voltas += 1;
        let n = n.clamp(1, linhas.len());
        if voltas > 100 || linhas[n - 1] == MARCA {
            // Sem saber o que tirar, sai o capítulo inteiro.
            return Ok((
                MARCA.into(),
                vec![Retirada {
                    linha: 1,
                    motivo: motivo.into(),
                }],
            ));
        }
        // Senha cadastrada partida entre linhas: a de cima vai junto.
        if motivo == "senha cadastrada" && n > 1 && !tem_senha(estado, &linhas[n - 1]).await? {
            achadas.insert(n - 1, motivo);
            linhas[n - 2] = MARCA.into();
        }
        // Chave PEM: o corpo está nas linhas de baixo.
        if linhas[n - 1].contains("-----BEGIN") {
            for l in &mut linhas[n..] {
                let fim = l.contains("-----END");
                l.clear();
                if fim {
                    break;
                }
            }
        }
        achadas.insert(n, motivo);
        linhas[n - 1] = MARCA.into();
    }
    let retiradas = achadas
        .into_iter()
        .map(|(linha, m)| Retirada {
            linha,
            motivo: m.into(),
        })
        .collect();
    Ok((linhas.join("\n"), retiradas))
}

#[derive(Serialize, Deserialize)]
struct Previa {
    titulo: Option<String>,
    autor: Option<String>,
    avisos: Vec<String>,
    capitulos: Vec<Capitulo>,
}

#[derive(Serialize, Deserialize)]
struct Capitulo {
    titulo: String,
    descricao: String,
    texto: String,
    avisos: Vec<String>,
    retiradas: Vec<Retirada>,
}

async fn avisos(estado: &Estado, avisos: &[String]) -> Result<Vec<String>, Erro> {
    let mut limpos = Vec::new();
    for a in avisos.iter().take(200) {
        let a = linha(estado, a).await?;
        limpos.push(a.unwrap_or_else(|| "aviso retirado".into()));
    }
    Ok(limpos)
}

/// Confere forma e tamanho e limpa tudo o que vai ser gravado na prévia.
async fn previa(estado: &Estado, livro: Livro) -> Result<Previa, Erro> {
    let total: usize = livro.capitulos.iter().map(|c| c.texto.len()).sum();
    if livro.capitulos.is_empty()
        || livro.capitulos.len() > CAPITULOS
        || total > 24 * 1024 * 1024
        || livro.capitulos.iter().any(|c| c.texto.len() > TEXTO)
    {
        return Err(Erro::Invalido(FORA_DO_ESPERADO));
    }
    let mut capitulos = Vec::new();
    for (i, c) in livro.capitulos.into_iter().enumerate() {
        let texto: String = c
            .texto
            .chars()
            .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
            .collect();
        let texto = tokio::task::spawn_blocking(move || conversor::neutralizar(&texto))
            .await
            .map_err(|e| Erro::Interno(e.to_string()))?;
        if texto.len() > TEXTO {
            return Err(Erro::Invalido(FORA_DO_ESPERADO));
        }
        let (texto, retiradas) = retirar(estado, &texto).await?;
        let mut descricao = linha(estado, &c.descricao).await?.unwrap_or_default();
        descricao.truncate(descricao.floor_char_boundary(160));
        let titulo = linha(estado, &c.titulo).await?;
        capitulos.push(Capitulo {
            titulo: titulo.unwrap_or_else(|| format!("Capítulo {}", i + 1)),
            descricao,
            texto,
            avisos: avisos(estado, &c.avisos).await?,
            retiradas,
        });
    }
    let ficha = async |s: Option<String>| match s {
        Some(s) => linha(estado, &s).await,
        None => Ok(None),
    };
    Ok(Previa {
        titulo: ficha(livro.titulo).await?,
        autor: ficha(livro.autor).await?,
        avisos: avisos(estado, &livro.avisos).await?,
        capitulos,
    })
}

fn cliente() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        // Folga para a vez no conversor: uma conversão leva até 3 min.
        .timeout(Duration::from_secs(20 * 60))
        .build()
        .map_err(|_| DESLIGADO.into())
}

/// Manda o arquivo ao conversor. O erro que volta ainda é texto de estranho.
async fn pedir(url: &str, arquivo: axum::body::Bytes) -> Result<Livro, String> {
    let mut resposta = cliente()?
        .post(url)
        .body(arquivo)
        .send()
        .await
        .map_err(|_| "o conversor não respondeu; envie o arquivo de novo".to_string())?;
    let status = resposta.status();
    let mut corpo = Vec::new();
    while let Some(parte) = resposta
        .chunk()
        .await
        .map_err(|_| "a resposta do conversor chegou incompleta".to_string())?
    {
        if corpo.len() + parte.len() > RESPOSTA {
            return Err(FORA_DO_ESPERADO.into());
        }
        corpo.extend_from_slice(&parte);
    }
    if status.is_success() {
        // O erro do serde pode repetir o conteúdo: não sai daqui.
        return serde_json::from_slice(&corpo).map_err(|_| FORA_DO_ESPERADO.into());
    }
    let erro = serde_json::from_slice::<Value>(&corpo).ok();
    Err(erro
        .and_then(|v| v["erro"].as_str().map(str::to_string))
        .unwrap_or_else(|| "a conversão falhou".into()))
}

async fn converter(estado: &Estado, id: &str, arquivo: axum::body::Bytes) -> Result<(), Erro> {
    let _vez = estado.importacoes.vez.lock().await;
    let feito = match pedir(&estado.cfg.conversor, arquivo).await {
        Ok(livro) => match previa(estado, livro).await {
            Ok(p) => Ok(json!(p)),
            Err(Erro::Invalido(m)) => Err(m.to_string()),
            Err(e) => return Err(e),
        },
        Err(m) => Err(linha(estado, &m)
            .await?
            .unwrap_or_else(|| "a conversão falhou".into())),
    };
    let (situacao, resultado, erro) = match feito {
        Ok(p) => ("pronta", Some(p), None),
        Err(m) => ("falhou", None, Some(m)),
    };
    sqlx::query(
        "UPDATE importacoes SET estado = $2, resultado = $3, erro = $4
         WHERE id = $1 AND estado = 'convertendo'",
    )
    .bind(id)
    .bind(situacao)
    .bind(resultado)
    .bind(erro)
    .execute(&estado.cfg.pool)
    .await?;
    Ok(())
}

async fn falhar(estado: &Estado, id: Option<&str>, motivo: &str) -> Result<(), sqlx::Error> {
    // Sem `id`: as que ficaram para trás.
    sqlx::query(
        "UPDATE importacoes SET estado = 'falhou', erro = $2 WHERE estado = 'convertendo'
           AND (id = $1 OR $1 IS NULL)",
    )
    .bind(id)
    .bind(motivo)
    .execute(&estado.cfg.pool)
    .await?;
    Ok(())
}

/// Na subida: o arquivo estava na memória, então o que convertia não volta.
pub(crate) async fn retomar(estado: &Estado) -> Result<(), sqlx::Error> {
    let motivo = "o servidor reiniciou no meio da conversão; envie o arquivo de novo";
    falhar(estado, None, motivo).await
}

/// Junto da limpeza de anexos: expira em 24 h e não deixa conversão presa.
pub(crate) async fn limpar(estado: &Estado) -> Result<(), Falha> {
    for sql in [
        "DELETE FROM importacoes WHERE criado_em < clock_timestamp() - interval '24 hours'",
        "DELETE FROM importacoes_envios WHERE criado_em < clock_timestamp() - interval '1 hour'",
        "UPDATE importacoes SET estado = 'falhou', erro = 'a conversão não terminou; envie de novo'
         WHERE estado = 'convertendo' AND criado_em < clock_timestamp() - interval '30 minutes'",
    ] {
        sqlx::query(sql).execute(&estado.cfg.pool).await?;
    }
    Ok(())
}

fn pendente(id: &str) -> Response {
    let corpo = json!({ "erro": "já há uma importação sua: importe ou cancele antes", "id": id });
    (StatusCode::CONFLICT, Json(corpo)).into_response()
}

async fn minha_pendente(estado: &Estado, autor: i64) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM importacoes WHERE autor_id = $1 AND estado <> 'falhou'
           AND criado_em > clock_timestamp() - interval '24 hours'",
    )
    .bind(autor)
    .fetch_optional(&estado.cfg.pool)
    .await
}

async fn contar_envio(estado: &Estado, autor: i64) -> Result<(), Erro> {
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('importacoes_envios'), hashtext($1))")
        .bind(autor.to_string())
        .execute(&mut *tx)
        .await?;
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM importacoes_envios WHERE autor_id = $1
         AND criado_em > clock_timestamp() - interval '1 hour'",
    )
    .bind(autor)
    .fetch_one(&mut *tx)
    .await?;
    if n >= POR_HORA {
        return Err(Erro::Limite);
    }
    sqlx::query("INSERT INTO importacoes_envios (autor_id) VALUES ($1)")
        .bind(autor)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Envio {
    nome: Option<String>,
}

pub async fn enviar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Consulta(envio): Consulta<Envio>,
    cabecalhos: HeaderMap,
    corpo: Body,
) -> Result<Response, Erro> {
    let autor = administrador(&estado, &eu).await?;
    anexos::conferir_origem(&cabecalhos)?;
    let tamanho: u64 = cabecalhos
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .filter(|&n| n > 0)
        .ok_or(Erro::Invalido("envie o arquivo inteiro no corpo do pedido"))?;
    if tamanho > estado.cfg.livro_max {
        return Err(Erro::Invalido(
            "o arquivo passa do limite de tamanho (LIVRO_MAX_MB)",
        ));
    }
    let vivo = cliente()
        .map_err(|_| Erro::Indisponivel(DESLIGADO))?
        .get(format!("{}/healthz", estado.cfg.conversor))
        .timeout(Duration::from_secs(5))
        .send()
        .await;
    if !vivo.is_ok_and(|r| r.status().is_success()) {
        return Err(Erro::Indisponivel(DESLIGADO));
    }
    if let Some(id) = minha_pendente(&estado, autor).await? {
        return Ok(pendente(&id));
    }
    let id = anexos::novo_id()?;
    // Antes de ler o corpo: é a vaga que limita a memória.
    let lugar = reservar(&estado, &id, autor, tamanho)?;
    contar_envio(&estado, autor).await?;
    let arquivo = tokio::time::timeout(Duration::from_secs(300), to_bytes(corpo, tamanho as usize))
        .await
        .map_err(|_| Erro::PedidoInvalido)?
        .map_err(|_| Erro::PedidoInvalido)?;
    let nome = linha(&estado, envio.nome.as_deref().unwrap_or_default()).await?;
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query(
        "DELETE FROM importacoes WHERE autor_id = $1
         AND (estado = 'falhou' OR criado_em <= clock_timestamp() - interval '24 hours')",
    )
    .bind(autor)
    .execute(&mut *tx)
    .await?;
    let novas = sqlx::query(
        "INSERT INTO importacoes (id, autor_id, arquivo, sha256) VALUES ($1, $2, $3, $4)
         ON CONFLICT (autor_id) DO NOTHING",
    )
    .bind(&id)
    .bind(autor)
    .bind(nome.as_deref().unwrap_or("arquivo"))
    .bind(Sha256::digest(&arquivo).to_vec())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    if novas == 0 {
        return Err(Erro::Invalido(
            "já há uma importação sua: importe ou cancele antes",
        ));
    }

    let (eles, este) = (estado.clone(), id.clone());
    let tarefa = tokio::spawn(async move {
        let _lugar = lugar;
        if let Err(e) = converter(&eles, &este, arquivo).await {
            eprintln!("importação falhou: {e:?}");
            let _ = falhar(&eles, Some(&este), "a conversão falhou; envie de novo").await;
        }
    });
    if let Some(vaga) = estado.importacoes.vagas.lock().unwrap().get_mut(&id) {
        vaga.tarefa = Some(tarefa.abort_handle());
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "id": id }))).into_response())
}

/// Onde começa cada título interno de um capítulo.
fn titulos(texto: &str) -> Vec<(usize, &str)> {
    let mut posicao = 0;
    let mut saida = Vec::new();
    for s in secoes::cortar(texto) {
        if !s.titulo.is_empty() {
            saida.push((posicao, s.titulo));
        }
        posicao += s.texto.len();
    }
    saida
}

struct Importacao {
    id: String,
    arquivo: String,
    sha256: Vec<u8>,
    estado: String,
    previa: Option<Previa>,
    erro: Option<String>,
    criado_em: String,
}

/// A importação de quem pede; a de outro administrador é igual a inexistente. `atual` é a própria.
async fn minha(estado: &Estado, id: &str, autor: i64) -> Result<Importacao, Erro> {
    type Linha = (
        String,
        String,
        Vec<u8>,
        String,
        Option<Value>,
        Option<String>,
        String,
    );
    let (id, arquivo, sha256, situacao, resultado, erro, criado_em): Linha = sqlx::query_as(
        "SELECT id, arquivo, sha256, estado, resultado, erro,
                to_char(criado_em AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM importacoes WHERE autor_id = $2 AND (id = $1 OR $1 = 'atual')
           AND criado_em > clock_timestamp() - interval '24 hours'",
    )
    .bind(id)
    .bind(autor)
    .fetch_optional(&estado.cfg.pool)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    let previa = resultado
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| Erro::Interno("prévia ilegível".into()))?;
    Ok(Importacao {
        id,
        arquivo,
        sha256,
        estado: situacao,
        previa,
        erro,
        criado_em,
    })
}

pub async fn obter(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<Json<Value>, Erro> {
    let autor = administrador(&estado, &eu).await?;
    let i = minha(&estado, &id, autor).await?;
    let previa = i.previa.map(|p| {
        let capitulos: Vec<Value> = p
            .capitulos
            .iter()
            .enumerate()
            .map(|(origem, c)| {
                let secoes: Vec<Value> = (1..)
                    .zip(titulos(&c.texto))
                    .map(|(secao, t)| json!({ "secao": secao, "titulo": t.1 }))
                    .collect();
                json!({ "origem": origem, "titulo": c.titulo, "descricao": c.descricao,
                    "bytes": c.texto.len(), "comeco": c.texto.chars().take(300).collect::<String>(),
                    "secoes": secoes, "avisos": c.avisos, "retiradas": c.retiradas })
            })
            .collect();
        json!({ "titulo": p.titulo, "autor": p.autor, "avisos": p.avisos, "capitulos": capitulos })
    });
    // Canais que vieram deste mesmo arquivo: são os que dá para atualizar.
    let mesmo_arquivo: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('grupo', g.nome, 'canal', c.nome,
                  'canal_id', c.id) ORDER BY c.id), '[]')
         FROM canais c JOIN categorias g ON g.id = c.categoria_id
         WHERE c.livro_sha256 = $1 AND c.arquivado_em IS NULL AND g.apagada_em IS NULL
           AND g.espaco = 'ia' AND NOT canal_apagado(c.id)",
    )
    .bind(&i.sha256)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(
        json!({ "id": i.id, "arquivo": i.arquivo, "sha256": hex(&i.sha256),
        "estado": i.estado, "erro": i.erro, "criado_em": i.criado_em, "previa": previa,
        "mesmo_arquivo": mesmo_arquivo }),
    ))
}

pub async fn cancelar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
    cabecalhos: HeaderMap,
) -> Result<StatusCode, Erro> {
    let autor = administrador(&estado, &eu).await?;
    anexos::conferir_origem(&cabecalhos)?;
    let apagada: String = sqlx::query_scalar(
        "DELETE FROM importacoes WHERE autor_id = $2 AND (id = $1 OR $1 = 'atual') RETURNING id",
    )
    .bind(&id)
    .bind(autor)
    .fetch_optional(&estado.cfg.pool)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    let vaga = estado.importacoes.vagas.lock().unwrap().remove(&apagada);
    if let Some(tarefa) = vaga.and_then(|v| v.tarefa) {
        tarefa.abort();
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aplicar {
    grupo: String,
    canal: String,
    #[serde(default)]
    atualizar: bool,
    capitulos: Vec<Item>,
}

/// Um capítulo escolhido da prévia; o texto nunca vem do cliente.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    origem: usize,
    titulo: Option<String>,
    descricao: Option<String>,
    /// Vai para o fim da página anterior.
    #[serde(default)]
    juntar: bool,
    #[serde(default)]
    dividir: Vec<Corte>,
}

/// A página nova começa no título interno `secao` da prévia.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Corte {
    secao: usize,
    titulo: Option<String>,
    descricao: Option<String>,
}

struct Pagina {
    /// Capítulo e seção de origem: o mesmo pedaço cai na mesma página ao atualizar.
    chave: (usize, usize),
    titulo: String,
    descricao: String,
    texto: String,
}

fn montar(previa: &Previa, itens: &[Item]) -> Result<Vec<Pagina>, Erro> {
    let mut paginas: Vec<Pagina> = Vec::new();
    let mut anterior = None;
    for item in itens {
        let c = previa
            .capitulos
            .get(item.origem)
            .filter(|_| anterior.is_none_or(|a| item.origem > a))
            .ok_or(Erro::Invalido(
                "capítulos repetidos, fora de ordem ou inexistentes",
            ))?;
        anterior = Some(item.origem);
        let internos = titulos(&c.texto);
        let titulo = item.titulo.as_deref().unwrap_or(&c.titulo);
        let mut cortes = vec![(0, 0, titulo, item.descricao.as_deref())];
        for d in &item.dividir {
            let (onde, nome) = d
                .secao
                .checked_sub(1)
                .and_then(|i| internos.get(i))
                .filter(|_| d.secao > cortes.last().map_or(0, |c| c.0))
                .ok_or(Erro::Invalido(
                    "divisão num título que não existe ou fora de ordem",
                ))?;
            let nome = d.titulo.as_deref().unwrap_or(nome);
            cortes.push((d.secao, *onde, nome, d.descricao.as_deref()));
        }
        for (i, &(secao, de, titulo, descricao)) in cortes.iter().enumerate() {
            let ate = cortes.get(i + 1).map_or(c.texto.len(), |c| c.1);
            let texto = c.texto[de..ate].trim();
            if texto.is_empty() {
                continue;
            }
            if item.juntar && i == 0 {
                let pagina = paginas
                    .last_mut()
                    .ok_or(Erro::Invalido("não há capítulo anterior para juntar"))?;
                pagina.texto.push_str("\n\n");
                pagina.texto.push_str(texto);
                continue;
            }
            let descricao = match descricao {
                Some(d) => d.trim().to_string(),
                None if item.dividir.is_empty() => c.descricao.clone(),
                None => {
                    let nomes: Vec<String> =
                        titulos(texto).iter().map(|t| t.1.to_string()).collect();
                    conversor::descrever(&nomes, texto)
                }
            };
            if descricao.len() > 160 || descricao.contains(['\n', '\r']) {
                return Err(Erro::Invalido("a descrição é uma linha de até 160 bytes"));
            }
            let titulo = conversor::titulo_limpo(titulo);
            if titulo.is_empty() {
                return Err(Erro::Invalido("título vazio"));
            }
            paginas.push(Pagina {
                chave: (item.origem, secao),
                titulo,
                descricao,
                texto: texto.to_string(),
            });
        }
    }
    if paginas.is_empty() {
        return Err(Erro::Invalido("escolha ao menos um capítulo"));
    }
    Ok(paginas)
}

/// `Capítulo · Livro`, dentro dos 300 bytes e sem repetir no livro.
fn titulo(capitulo: &str, parte: usize, livro: &str, usados: &mut HashSet<String>) -> String {
    let mut base = capitulo.to_string();
    base.truncate(base.floor_char_boundary(300 - livro.len().min(100) - 30));
    if parte > 1 {
        base = format!("{base} (parte {parte})");
    }
    let mut titulo = format!("{base} · {livro}");
    let mut n = 1;
    while !usados.insert(titulo.to_lowercase()) {
        n += 1;
        titulo = format!("{base} ({n}) · {livro}");
    }
    titulo
}

fn entradas(
    paginas: Vec<Pagina>,
    canal: &str,
    autor: Option<&str>,
    arquivo: &str,
    sha256: &str,
) -> Result<Vec<Entrada>, Erro> {
    let cabecalho = |titulo: String, descricao: String| formato::Cabecalho {
        titulo,
        tipo: "doc".into(),
        revisar_em: None,
        descricao: (!descricao.is_empty()).then_some(descricao),
    };
    let mut usados = HashSet::new();
    let mut capitulos = Vec::new();
    for p in paginas {
        for (n, parte) in (1..).zip(secoes::partes(&p.texto, TEXTO)) {
            let sufixo = if n > 1 {
                format!("-p{n}")
            } else {
                String::new()
            };
            capitulos.push(Entrada {
                caminho: format!("livro/{:04}-{}{sufixo}.md", p.chave.0 + 1, p.chave.1),
                canal: 0,
                cabecalho: cabecalho(
                    titulo(&p.titulo, n, canal, &mut usados),
                    p.descricao.clone(),
                ),
                texto: parte.to_string(),
            });
        }
    }
    if capitulos.len() > CAPITULOS {
        return Err(Erro::Invalido("o livro passa de 1.000 páginas do Lastro"));
    }
    let mut sobre = String::new();
    if let Some(autor) = autor {
        sobre += &format!("- Autor: {autor}\n");
    }
    sobre += &format!("- Arquivo: {arquivo}\n- SHA-256: {sha256}\n\n## Sumário\n\n");
    for c in &capitulos {
        let t = &c.cabecalho.titulo;
        sobre += &if t.contains(['[', ']', '|', '#']) {
            format!("- {t}\n")
        } else {
            format!("- [[{t}]]\n")
        };
    }
    // Primeiro: é a página de abertura do livro. As ligações se prendem quando os alvos entram.
    capitulos.insert(
        0,
        Entrada {
            caminho: "livro/sobre.md".into(),
            canal: 0,
            cabecalho: cabecalho(
                titulo("Sobre o livro", 1, canal, &mut HashSet::new()),
                "Autor, arquivo de origem e sumário".into(),
            ),
            texto: conversor::neutralizar(&sobre),
        },
    );
    Ok(capitulos)
}

fn recusa(status: StatusCode, corpo: Value) -> Response {
    (status, Json(corpo)).into_response()
}

pub async fn aplicar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
    cabecalhos: HeaderMap,
    Corpo(a): Corpo<Aplicar>,
) -> Result<Response, Erro> {
    let autor = administrador(&estado, &eu).await?;
    anexos::conferir_origem(&cabecalhos)?;
    let i = minha(&estado, &id, autor).await?;
    let previa = i
        .previa
        .ok_or(Erro::Invalido("a conversão ainda não terminou ou falhou"))?;
    let (grupo, canal) = (a.grupo.trim(), a.canal.trim());
    for (campo, nome) in [("grupo", grupo), ("canal", canal)] {
        canais::validar(nome, None)?;
        if barrado(&estado, nome).await?.is_some() {
            return Err(Erro::PareceSenha(campo));
        }
    }
    let existente: Option<(i64, bool)> = sqlx::query_as(
        "SELECT id, arquivada_em IS NOT NULL FROM categorias
         WHERE espaco = 'ia' AND apagada_em IS NULL AND lower(nome) = lower($1)",
    )
    .bind(grupo)
    .fetch_optional(&estado.cfg.pool)
    .await?;
    if existente.is_some_and(|g| g.1) {
        return Err(Erro::Invalido("o grupo está arquivado"));
    }
    type Canal = (String, Option<String>, Option<Vec<u8>>, bool);
    let destino: Option<Canal> = sqlx::query_as(
        "SELECT nome, livro, livro_sha256, arquivado_em IS NOT NULL FROM canais
         WHERE categoria_id = $1 AND lower(nome) = lower($2)",
    )
    .bind(existente.map(|g| g.0))
    .bind(canal)
    .fetch_optional(&estado.cfg.pool)
    .await?;
    // O canal que já existe dita o nome: outra caixa no pedido não renomeia os capítulos.
    let canal = destino.as_ref().map_or(canal, |d| d.0.as_str());
    let identidade = match &destino {
        None if a.atualizar => {
            return Err(Erro::Invalido(
                "não há este livro nesse grupo para atualizar",
            ));
        }
        None => format!("livro-{}", i.id),
        Some((_, livro, sha, arquivado)) => {
            // Só o mesmo arquivo atualiza: nunca mistura dois livros.
            let mesmo = !arquivado && sha.as_ref() == Some(&i.sha256);
            match livro {
                Some(livro) if a.atualizar && mesmo => livro.clone(),
                _ => {
                    return Ok(recusa(
                        StatusCode::CONFLICT,
                        json!({ "erro": "já existe um canal com esse nome: escolha outro ou atualize o livro",
                                "pode_atualizar": mesmo }),
                    ));
                }
            }
        }
    };
    let paginas = montar(&previa, &a.capitulos)?;
    let entradas = entradas(
        paginas,
        canal,
        previa.autor.as_deref(),
        &i.arquivo,
        &hex(&i.sha256),
    )?;
    let titulos: HashMap<String, String> = entradas
        .iter()
        .map(|e| (e.caminho.clone(), e.cabecalho.titulo.clone()))
        .collect();
    let lote = Lote {
        nome: identidade,
        grupo: grupo.to_string(),
        canais: vec![Pasta {
            pasta: "livro".into(),
            nome: canal.to_string(),
        }],
        entradas,
        barradas: Vec::new(),
        imagens: None,
        livro: Some(LivroLote {
            importacao: i.id,
            sha256: i.sha256,
        }),
    };
    let opcoes = Opcoes {
        aplicar: true,
        quem_ve: None,
        espaco: "ia",
        pular_barradas: false,
        tudo_ou_nada: true,
        pai: None,
    };
    let r = pacote::gravar(&estado, &eu, lote, &opcoes, |_| {})
        .await
        .map_err(|e| match e.downcast::<sqlx::Error>() {
            Ok(e) => Erro::from(*e),
            Err(e) => Erro::Interno(e.to_string()),
        })?;
    // Nenhuma das duas listas repete conteúdo: título, linha e motivo.
    if !r.barradas.is_empty() {
        let barradas: Vec<Value> = r
            .barradas
            .iter()
            .map(|b| json!({ "pagina": titulos.get(&b.caminho), "linha": b.linha, "motivo": b.motivo }))
            .collect();
        return Ok(recusa(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "erro": "há páginas barradas; nada foi gravado", "barradas": barradas }),
        ));
    }
    if !r.gravado {
        let conflitos: Vec<Value> = r
            .conflitos
            .iter()
            .map(|c| json!({ "pagina": titulos.get(&c.caminho), "motivo": c.motivo }))
            .collect();
        return Ok(recusa(
            StatusCode::CONFLICT,
            json!({ "erro": "há conflitos; nada foi gravado", "conflitos": conflitos }),
        ));
    }
    let canal_id: i64 = sqlx::query_scalar(
        "SELECT id FROM canais WHERE categoria_id = $1 AND lower(nome) = lower($2)",
    )
    .bind(r.categoria)
    .bind(canal)
    .fetch_one(&estado.cfg.pool)
    .await?;
    Ok(Json(
        json!({ "canal_id": canal_id, "grupo_id": r.categoria, "novas": r.novas.len(),
        "atualizadas": r.atualizadas.len(), "iguais": r.iguais }),
    )
    .into_response())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn acha_as_barras_que_o_conversor_partiu() {
        let t = conversor::quebrar_marcas("um\nx ||Valor-99|| y\nsolto ||aqui\n");
        assert_eq!(escondidas(&t), [2]);
    }

    #[test]
    fn fila_de_cinco_quinhentos_mega_e_uma_por_pessoa() {
        let vaga = |autor, bytes| Vaga {
            autor,
            bytes,
            tarefa: None,
        };
        let mut vagas: HashMap<String, Vaga> =
            (0..4).map(|i| (i.to_string(), vaga(i, 1))).collect();
        assert!(cabe(&vagas, 9, ESPERA - 4).is_ok());
        assert!(cabe(&vagas, 9, ESPERA - 3).is_err());
        assert!(cabe(&vagas, 0, 1).is_err());
        vagas.insert("5".into(), vaga(5, 1));
        assert!(cabe(&vagas, 9, 1).is_err());
    }
}
