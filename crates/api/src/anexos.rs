//! Imagens privadas, vinculadas à página na transação que grava a revisão.

use std::{
    io::Cursor,
    sync::{Arc, LazyLock},
    time::Duration,
};

use axum::{
    Json,
    body::to_bytes,
    extract::{FromRequest, Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
};
use pulldown_cmark::{Event, LinkType, Parser, Tag};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use tokio::sync::Semaphore;

use crate::{
    acesso::Visao,
    documentos,
    erro::{Corpo, Erro},
    estado::Estado,
    fila,
    sessao::Autenticado,
};

const MIB: usize = 1024 * 1024;
const INVALIDA: Erro = Erro::Invalido("use uma imagem PNG, JPEG ou WebP válida, até 40 megapixels");
static VAGAS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

fn limite(nome: &str, padrao: usize, teto: usize) -> usize {
    std::env::var(nome)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| (1..=teto).contains(v))
        .unwrap_or(padrao)
        * MIB
}

/// Limite de entrada e saída, em bytes.
pub(crate) fn limite_envio() -> usize {
    limite("ANEXO_MAX_MB", 10, 64)
}

fn id_valido(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn destinos(texto: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
    Parser::new(texto)
        .into_offset_iter()
        .filter_map(|(evento, trecho)| {
            let Event::Start(Tag::Image {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) = evento
            else {
                return None;
            };
            let (_, destino) = texto[trecho.clone()].strip_suffix(')')?.rsplit_once("](")?;
            let fim = trecho.end - 1;
            (destino == dest_url.as_ref()).then_some((fim - destino.len()..fim, destino))
        })
}

fn referencias(texto: &str) -> impl Iterator<Item = &str> {
    destinos(texto)
        .filter_map(|(_, destino)| destino.strip_prefix("anexo:").filter(|id| id_valido(id)))
}

pub(crate) struct Imagem {
    pub tipo: &'static str,
    pub largura: i32,
    pub altura: i32,
    pub bytes: Vec<u8>,
}

/// Reconhece somente os marcadores emitidos pelo codificador e um EOI final.
fn jpeg_limpo(dados: &[u8]) -> bool {
    let Some(mut resto) = dados.strip_prefix(&[0xff, 0xd8]) else {
        return false;
    };
    let mut scan = false;
    let mut viu_sos = false;
    let mut viu_jfif = false;
    loop {
        if scan {
            let Some(pos) = resto.iter().position(|&byte| byte == 0xff) else {
                return false;
            };
            resto = &resto[pos..];
        }
        let Some((&0xff, depois)) = resto.split_first() else {
            return false;
        };
        let Some((&marca, depois)) = depois.split_first() else {
            return false;
        };
        resto = depois;
        match marca {
            0x00 | 0xd0..=0xd7 if scan => continue,
            0xd9 => return viu_sos && resto.is_empty(),
            0xe0 | 0xdb | 0xc0 | 0xc4 | 0xdd | 0xda => {}
            _ => return false,
        }
        let Some((&[a, b], _)) = resto.split_first_chunk::<2>() else {
            return false;
        };
        let tamanho = usize::from(u16::from_be_bytes([a, b]));
        let Some(segmento) = resto.get(2..tamanho) else {
            return false;
        };
        if marca == 0xe0 {
            if viu_jfif
                || viu_sos
                || segmento.len() != 14
                || !segmento.starts_with(b"JFIF\0\x01\x02")
                || segmento[7] > 2
                || segmento[12..] != [0, 0]
            {
                return false;
            }
            viu_jfif = true;
        }
        resto = &resto[tamanho..];
        scan = marca == 0xda;
        viu_sos |= scan;
    }
}

fn decodificar(dados: &[u8], preservar_jpeg: bool) -> Result<Imagem, Erro> {
    let formato = image::guess_format(dados).map_err(|_| INVALIDA)?;
    let mut tipo = match formato {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::WebP => "image/webp",
        _ => return Err(INVALIDA),
    };
    let mut reader = ImageReader::with_format(Cursor::new(dados), formato);
    let mut limites = Limits::default();
    limites.max_alloc = Some(384 * MIB as u64);
    reader.limits(limites);
    let mut decoder = reader.into_decoder().map_err(|_| INVALIDA)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 {
        return Err(INVALIDA);
    }
    // shortcut: converte os pixels sem aplicar o perfil de cor da origem.
    let orientacao = decoder.orientation().map_err(|_| INVALIDA)?;
    let mut pixels = DynamicImage::from_decoder(decoder).map_err(|_| INVALIDA)?;
    if preservar_jpeg && formato == ImageFormat::Jpeg && jpeg_limpo(dados) {
        return Ok(Imagem {
            tipo,
            largura: w as i32,
            altura: h as i32,
            bytes: dados.to_vec(),
        });
    }
    pixels.apply_orientation(orientacao);
    let mut saida = Cursor::new(Vec::new());
    if formato == ImageFormat::Jpeg {
        JpegEncoder::new_with_quality(&mut saida, 90).encode_image(&pixels)
    } else {
        pixels.write_to(&mut saida, formato)
    }
    .map_err(|_| INVALIDA)?;
    if formato == ImageFormat::WebP {
        let mut png = Cursor::new(Vec::new());
        pixels
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|_| INVALIDA)?;
        if png.position() < saida.position() {
            saida = png;
            tipo = "image/png";
        }
    }
    let bytes = saida.into_inner();
    if bytes.len() > limite_envio() {
        return Err(Erro::Invalido(
            "a imagem tratada excede o limite de tamanho",
        ));
    }
    Ok(Imagem {
        tipo,
        largura: pixels.width() as i32,
        altura: pixels.height() as i32,
        bytes,
    })
}

/// Limita operações concorrentes inclusive após expirar o prazo da resposta.
fn vaga() -> Result<tokio::sync::OwnedSemaphorePermit, Erro> {
    VAGAS
        .clone()
        .try_acquire_owned()
        .map_err(|_| Erro::Indisponivel("tratamento de imagens ocupado, tente de novo"))
}

async fn tratar(
    dados: impl AsRef<[u8]> + Send + 'static,
    vaga: tokio::sync::OwnedSemaphorePermit,
    preservar_jpeg: bool,
) -> Result<Imagem, Erro> {
    // shortcut: o processo bloqueante mantém a vaga até sair, em até 16 s após iniciar.
    let trabalho = tokio::task::spawn_blocking(move || {
        let _vaga = vaga;
        executar_decoder(dados.as_ref(), preservar_jpeg)
    });
    tokio::time::timeout(Duration::from_secs(15), trabalho)
        .await
        .map_err(|_| Erro::Invalido("a imagem demorou demais para ser tratada"))?
        .map_err(|e| Erro::Interno(e.to_string()))?
}

#[cfg(test)]
fn executar_decoder(dados: &[u8], preservar_jpeg: bool) -> Result<Imagem, Erro> {
    decodificar(dados, preservar_jpeg)
}

#[cfg(not(test))]
fn executar_decoder(dados: &[u8], preservar_jpeg: bool) -> Result<Imagem, Erro> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    let mut processo = Command::new("/usr/bin/timeout")
        .args([
            "-k",
            "1s",
            "15s",
            "/bin/sh",
            "-c",
            "ulimit -v 1048576 && exec \"$1\" tratar-imagem \"$2\"",
            "lastro",
        ])
        .arg(std::env::current_exe().map_err(|e| Erro::Interno(e.to_string()))?)
        .arg(if preservar_jpeg { "pacote" } else { "original" })
        .env_clear()
        .env("ANEXO_MAX_MB", (limite_envio() / MIB).to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Erro::Interno(e.to_string()))?;
    let mut entrada = processo.stdin.take().expect("stdin em pipe");
    let saida = std::thread::scope(|escopo| {
        escopo.spawn(move || {
            let _ = entrada.write_all(dados);
        });
        processo.wait_with_output()
    })
    .map_err(|e| Erro::Interno(e.to_string()))?;
    if !saida.status.success() {
        return Err(INVALIDA);
    }
    let [tag, largura @ ..] = saida.stdout.get(..5).ok_or(INVALIDA)? else {
        return Err(INVALIDA);
    };
    let altura = saida.stdout.get(5..9).ok_or(INVALIDA)?;
    Ok(Imagem {
        tipo: match tag {
            1 => "image/png",
            2 => "image/jpeg",
            3 => "image/webp",
            _ => return Err(INVALIDA),
        },
        largura: i32::from_be_bytes(largura.try_into().map_err(|_| INVALIDA)?),
        altura: i32::from_be_bytes(altura.try_into().map_err(|_| INVALIDA)?),
        bytes: saida.stdout[9..].to_vec(),
    })
}

/// Lê a entrada limitada e escreve o cabeçalho binário seguido da imagem normalizada.
pub(crate) fn processo_decoder(preservar_jpeg: bool) -> Result<(), crate::Falha> {
    use std::io::{Read, Write};
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(limite_envio() as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limite_envio() {
        return Err(INVALIDA.into());
    }
    let imagem = decodificar(&bytes, preservar_jpeg)?;
    let tag = match imagem.tipo {
        "image/png" => 1,
        "image/jpeg" => 2,
        "image/webp" => 3,
        _ => return Err(INVALIDA.into()),
    };
    let mut saida = std::io::stdout().lock();
    saida.write_all(&[tag])?;
    saida.write_all(&imagem.largura.to_be_bytes())?;
    saida.write_all(&imagem.altura.to_be_bytes())?;
    saida.write_all(&imagem.bytes)?;
    Ok(())
}

async fn contar_envio(estado: &Estado, autor: i64) -> Result<(), Erro> {
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('anexos_envios'), hashtext($1))")
        .bind(autor.to_string())
        .execute(&mut *tx)
        .await?;
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM anexos_envios WHERE autor_id = $1
         AND criado_em > clock_timestamp() - interval '1 hour'",
    )
    .bind(autor)
    .fetch_one(&mut *tx)
    .await?;
    if n >= 60 {
        return Err(Erro::MuitasTentativas);
    }
    sqlx::query("INSERT INTO anexos_envios (autor_id) VALUES ($1)")
        .bind(autor)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Persiste a imagem normalizada e verifica a cota global na transação.
pub(crate) async fn gravar(
    conexao: &mut PgConnection,
    id: &str,
    autor: i64,
    imagem: &Imagem,
) -> Result<(), Erro> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('anexos.cota'))")
        .execute(&mut *conexao)
        .await?;
    let usado: i64 =
        sqlx::query_scalar("SELECT coalesce(sum(tamanho), 0) FROM anexos WHERE apagado_em IS NULL")
            .fetch_one(&mut *conexao)
            .await?;
    let teto = limite("ANEXOS_TOTAL_MB", 5000, 1_000_000) as i64;
    let tamanho = imagem.bytes.len() as i32;
    let novo = usado + i64::from(tamanho);
    if novo > teto {
        return Err(Erro::Invalido("limite total de imagens atingido"));
    }
    sqlx::query(
        "INSERT INTO anexos (id, autor_id, tipo, largura, altura, tamanho, sha256, conteudo)
         VALUES ($1, $2, $3, $4, $5, $6, sha256($7), $7)",
    )
    .bind(id)
    .bind(autor)
    .bind(imagem.tipo)
    .bind(imagem.largura)
    .bind(imagem.altura)
    .bind(tamanho)
    .bind(&imagem.bytes)
    .execute(&mut *conexao)
    .await?;
    if usado < teto * 9 / 10 && novo >= teto * 9 / 10 {
        fila::auditar(
            conexao,
            autor,
            "anexos.cota",
            "sistema",
            json!({"bytes": novo, "limite": teto}),
        )
        .await?;
    }
    Ok(())
}

/// Gera identificador aleatório de 128 bits.
pub(crate) fn novo_id() -> Result<String, Erro> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Erro::Interno(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Guarda uma imagem pendente, visível apenas ao autor.
pub async fn enviar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    pedido: Request,
) -> Result<Response, Erro> {
    conferir_origem(pedido.headers())?;
    let autor = eu.sessao.usuario;
    contar_envio(&estado, autor).await?;
    let vaga = vaga()?;
    let dados = tokio::time::timeout(
        Duration::from_secs(15),
        to_bytes(pedido.into_body(), limite_envio()),
    )
    .await
    .map_err(|_| Erro::PedidoInvalido)?
    .map_err(|_| Erro::Invalido("a imagem excede o limite de tamanho"))?;
    let imagem = tratar(dados, vaga, false).await?;
    let id = novo_id()?;
    let mut tx = estado.cfg.pool.begin().await?;
    fila::entre_mudancas(&mut tx).await?;
    let ativo: bool = sqlx::query_scalar("SELECT ativo FROM usuarios WHERE id = $1 FOR SHARE")
        .bind(autor)
        .fetch_one(&mut *tx)
        .await?;
    if !ativo {
        return Err(Erro::NaoAutenticado);
    }
    gravar(&mut tx, &id, autor, &imagem).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({
        "id": id, "largura": imagem.largura, "altura": imagem.altura, "tamanho": imagem.bytes.len()
    }))).into_response())
}

pub(crate) fn conferir_origem(cabecalhos: &HeaderMap) -> Result<(), Erro> {
    let Some(origem) = cabecalhos.get(header::ORIGIN) else {
        return Ok(());
    };
    let origem = origem.to_str().map_err(|_| Erro::Proibido)?;
    let (esquema, autoridade) = origem.split_once("://").ok_or(Erro::Proibido)?;
    let host = cabecalhos.get(header::HOST).and_then(|v| v.to_str().ok());
    if !matches!(esquema, "https" | "http") || host != Some(autoridade) {
        return Err(Erro::Proibido);
    }
    Ok(())
}

/// Entrega bytes a quem pode ver a página ou ao autor do rascunho.
pub async fn obter(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
) -> Result<Response, Erro> {
    let mut tx = estado.cfg.pool.begin().await?;
    fila::entre_mudancas(&mut tx).await?;
    let visao = Visao::ler(&mut tx, &eu.sessao).await?;
    let (tipo, conteudo, apagado_em, apagado_por): (
        String,
        Option<Vec<u8>>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT a.tipo, a.conteudo, a.apagado_em::text, u.nome
             FROM anexos a LEFT JOIN documentos d ON d.id = a.documento_id
             LEFT JOIN usuarios u ON u.id = a.apagado_por
             WHERE a.id = $1 AND (d.canal_id = ANY($2) OR
             (a.documento_id IS NULL AND a.autor_id = $3))",
    )
    .bind(&id)
    .bind(&visao.canais)
    .bind(visao.usuario)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Erro::NaoEncontrado)?;
    tx.commit().await?;
    let mut resposta = match conteudo {
        Some(bytes) => ([(header::CONTENT_TYPE, tipo)], bytes).into_response(),
        None => (
            StatusCode::GONE,
            Json(json!({
                "erro": "imagem apagada", "apagado_em": apagado_em, "apagado_por": apagado_por
            })),
        )
            .into_response(),
    };
    for (nome, valor) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_DISPOSITION, "inline; filename=imagem"),
        (header::CACHE_CONTROL, "private, no-store"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ] {
        resposta
            .headers_mut()
            .insert(nome, header::HeaderValue::from_static(valor));
    }
    Ok(resposta)
}

#[derive(Deserialize)]
struct Exclusao {
    motivo: String,
}

/// Apaga o conteúdo com senha recém-confirmada e preserva a trilha da exclusão.
pub async fn apagar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
    Path(id): Path<String>,
    pedido: Request,
) -> Result<StatusCode, Erro> {
    conferir_origem(pedido.headers())?;
    let Corpo(dados) = Corpo::<Exclusao>::from_request(pedido, &estado).await?;
    let motivo = dados.motivo.trim();
    if motivo.is_empty() || motivo.len() > 500 {
        return Err(Erro::Campo("motivo", "informe o motivo (até 500 bytes)"));
    }
    let mut tx = estado.cfg.pool.begin().await?;
    fila::entre_mudancas(&mut tx).await?;
    let visao = Visao::ler(&mut tx, &eu.sessao).await?;
    if !visao.administrador {
        return Err(Erro::Proibido);
    }
    if !eu.sessao.confirmado() {
        return Err(Erro::ConfirmarSenha);
    }
    if documentos::tem_chave(motivo).await? {
        return Err(Erro::PareceChave("motivo"));
    }
    if documentos::tem_senha(&estado, motivo).await? {
        return Err(Erro::PareceSenha("motivo"));
    }
    let alteradas = sqlx::query(
        "UPDATE anexos a SET conteudo = NULL, apagado_em = clock_timestamp(), apagado_por = $2
         WHERE a.id = $1 AND a.apagado_em IS NULL AND (
            (a.documento_id IS NULL AND a.autor_id = $2) OR
            EXISTS (SELECT FROM documentos d WHERE d.id = a.documento_id AND d.canal_id = ANY($3)))",
    ).bind(&id).bind(visao.usuario).bind(&visao.canais).execute(&mut *tx).await?;
    if alteradas.rows_affected() == 0 {
        return Err(Erro::NaoEncontrado);
    }
    fila::auditar(
        &mut tx,
        visao.usuario,
        "anexo.apagado",
        &format!("anexo:{id}"),
        json!({"motivo": motivo}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Liga os rascunhos do autor na ordem dos IDs para evitar conflito entre publicações.
pub(crate) async fn vincular(
    conexao: &mut PgConnection,
    documento: i64,
    autor: i64,
    texto: &str,
) -> Result<(), sqlx::Error> {
    let mut ids: Vec<_> = referencias(texto).collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        sqlx::query(
            "UPDATE anexos SET documento_id = $1
             WHERE id = $2 AND autor_id = $3 AND documento_id IS NULL AND apagado_em IS NULL",
        )
        .bind(documento)
        .bind(id)
        .bind(autor)
        .execute(&mut *conexao)
        .await?;
    }
    Ok(())
}

/// Remove rascunhos vencidos sem esperar por linhas em publicação.
pub(crate) async fn limpar(estado: &Estado) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM anexos WHERE id IN (
            SELECT id FROM anexos WHERE documento_id IS NULL AND apagado_em IS NULL
            AND criado_em <= clock_timestamp() - interval '24 hours'
            ORDER BY criado_em LIMIT 1000 FOR UPDATE SKIP LOCKED)",
    )
    .execute(&estado.cfg.pool)
    .await?;
    sqlx::query(
        "DELETE FROM anexos_envios WHERE criado_em <= clock_timestamp() - interval '1 hour'",
    )
    .execute(&estado.cfg.pool)
    .await?;
    Ok(())
}

/// Arquivos de imagem referidos no pacote, cada um pertencente a uma página.
pub(crate) type ImagensPacote = std::collections::HashMap<String, (String, String, [u8; 32])>;

/// Grava imagens da página na pasta compartilhada do pacote e reescreve os destinos.
pub(crate) async fn exportar(
    conexao: &mut PgConnection,
    raiz: &std::path::Path,
    documento: i64,
    texto: &str,
) -> Result<String, crate::Falha> {
    exportar_para(conexao, documento, texto, |nome, bytes| {
        let pasta = raiz.join("_imagens");
        std::fs::create_dir_all(&pasta)?;
        std::fs::write(pasta.join(nome), bytes)?;
        Ok(())
    })
    .await
}

/// Copia imagens da página para o destino e torna relativos os links do Markdown.
pub(crate) async fn exportar_para<E>(
    conexao: &mut PgConnection,
    documento: i64,
    texto: &str,
    mut gravar: impl FnMut(&str, &[u8]) -> Result<(), E>,
) -> Result<String, E>
where
    E: From<sqlx::Error> + From<Erro>,
{
    let mut saida = texto.to_string();
    let mut caminhos = std::collections::HashMap::new();
    for id in referencias(texto).collect::<std::collections::BTreeSet<_>>() {
        let imagem: Option<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT tipo, conteudo FROM anexos
             WHERE id = $1 AND documento_id = $2 AND apagado_em IS NULL",
        )
        .bind(id)
        .bind(documento)
        .fetch_optional(&mut *conexao)
        .await?;
        let Some((tipo, bytes)) = imagem else {
            continue;
        };
        let ext = match tipo.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => return Err(Erro::Interno("tipo de imagem inválido no banco".into()).into()),
        };
        let nome = format!("{id}.{ext}");
        gravar(&nome, &bytes)?;
        caminhos.insert(id, format!("../_imagens/{nome}"));
    }
    for (faixa, destino) in destinos(texto).collect::<Vec<_>>().into_iter().rev() {
        if let Some(caminho) = destino
            .strip_prefix("anexo:")
            .and_then(|id| caminhos.get(id))
        {
            saida.replace_range(faixa, caminho);
        }
    }
    Ok(saida)
}

async fn ler_imagem(
    raiz: &std::path::Path,
    id: &str,
    ext: &str,
) -> Result<(Imagem, [u8; 32]), crate::Falha> {
    use std::io::Read;
    let pasta = raiz.join("_imagens");
    if !std::fs::symlink_metadata(&pasta).is_ok_and(|m| m.is_dir()) {
        return Err("_imagens precisa ser uma pasta real".into());
    }
    let caminho = pasta.join(format!("{id}.{ext}"));
    if !std::fs::symlink_metadata(&caminho)
        .is_ok_and(|m| m.is_file() && m.len() <= limite_envio() as u64)
    {
        return Err("imagem ausente, grande demais ou link simbólico".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(caminho)?
        .take(limite_envio() as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limite_envio() {
        return Err("imagem grande demais".into());
    }
    let esperado = match ext {
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return Err("extensão de imagem inválida".into()),
    };
    if image::guess_format(&bytes)? != esperado {
        return Err("a extensão não corresponde ao conteúdo da imagem".into());
    }
    let hash = Sha256::digest(&bytes).into();
    Ok((tratar(bytes, vaga()?, true).await?, hash))
}

/// Valida as imagens na prévia, sem guardar os bytes de todas na memória.
pub(crate) async fn ler_referencias(
    raiz: &std::path::Path,
    texto: &str,
    pagina: &str,
    imagens: &mut ImagensPacote,
) -> Result<String, crate::Falha> {
    let mut saida = texto.to_string();
    for (faixa, destino) in destinos(texto).collect::<Vec<_>>().into_iter().rev() {
        let Some(nome) = destino.strip_prefix("../_imagens/") else {
            continue;
        };
        let (id, ext) = nome.split_once('.').ok_or("nome de imagem inválido")?;
        if !id_valido(id) || !matches!(ext, "png" | "jpg" | "webp") {
            return Err("nome de imagem inválido".into());
        }
        if let Some((dono, formato, _)) = imagens.get(id) {
            if dono != pagina || formato != ext {
                return Err("uma imagem do pacote deve pertencer a uma única página".into());
            }
        } else {
            let (_, hash) = ler_imagem(raiz, id, ext).await?;
            imagens.insert(id.to_owned(), (pagina.to_owned(), ext.to_owned(), hash));
        }
        saida.replace_range(faixa, &format!("anexo:{id}"));
    }
    Ok(saida)
}

/// Normaliza e grava imagens novas na transação da página importada.
pub(crate) async fn importar(
    conexao: &mut PgConnection,
    raiz: &std::path::Path,
    autor: i64,
    pagina: (&str, &str),
    imagens: &ImagensPacote,
) -> Result<(), crate::Falha> {
    let (caminho, texto) = pagina;
    for id in referencias(texto).collect::<std::collections::BTreeSet<_>>() {
        let Some((_, ext, hash)) = imagens.get(id).filter(|(dono, ..)| dono == caminho) else {
            continue;
        };
        let (imagem, atual) = ler_imagem(raiz, id, ext).await?;
        if atual != *hash {
            return Err("imagem alterada durante a importação".into());
        }
        gravar(conexao, id, autor, &imagem).await?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn somente_imagem_markdown_conta() {
        let id = "a".repeat(32);
        let link = format!("[x](anexo:{id})");
        let texto =
            format!("{link} `!{link}` \\!{link} !{link}\n\n    !{link}\n\n~~~md\n!{link}\n~~~");
        assert_eq!(referencias(&texto).collect::<Vec<_>>(), [id]);
    }

    #[test]
    fn webp_usa_png_quando_menor() {
        let pixels = DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * y) as u8, (x * x) as u8, (y * y) as u8])
        }));
        let mut webp = Cursor::new(Vec::new());
        pixels.write_to(&mut webp, ImageFormat::WebP).unwrap();
        let imagem = decodificar(webp.get_ref(), false).unwrap();
        assert_eq!(imagem.tipo, "image/png");
        assert!(imagem.bytes.len() < webp.get_ref().len());
    }

    #[test]
    fn formatos_recusados_ou_corrompidos() {
        for bytes in [
            b"<html><img src=x>".as_slice(),
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"PK\x03\x04",
            b"\x89PNG\r\n\x1a\n",
        ] {
            assert!(matches!(decodificar(bytes, false), Err(Erro::Invalido(_))));
        }
    }

    #[test]
    fn jpeg_aplica_orientacao_e_remove_exif() {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&DynamicImage::new_rgb8(3, 2))
            .unwrap();
        let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut com_exif = vec![0xff, 0xd8, 0xff, 0xe1];
        com_exif.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        com_exif.extend_from_slice(exif);
        com_exif.extend_from_slice(&jpeg[2..]);
        let imagem = decodificar(&com_exif, false).unwrap();
        assert_eq!((imagem.largura, imagem.altura), (2, 3));
        assert!(!imagem.bytes.windows(6).any(|janela| janela == b"Exif\0\0"));
    }

    #[test]
    fn png_acima_de_quarenta_megapixels() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_luma8(4100, 10000)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        assert!(matches!(
            decodificar(png.get_ref(), false),
            Err(Erro::Invalido(_))
        ));
    }
}
