//! A mesma árvore de Markdown para a linha de comando e para o ZIP.
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::Bytes,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::*;
use crate::{acesso::Visao, sessao::Sessao};

pub(super) const FORMATO_TUDO: &str = "lastro-exportacao/1";
pub(super) const TAMANHO_NOTA: u64 = 768 * 1024;
const LIMITE_ZIP: usize = 64 * 1024 * 1024;
static USUARIOS: Mutex<Option<HashSet<i64>>> = Mutex::new(None);
const ITENS_ZIP: usize = 10_000;
static EXPORTACOES: Semaphore = Semaphore::const_new(2);

#[derive(sqlx::FromRow)]
struct Grupo {
    id: i64,
    nome: String,
    espaco: String,
    pai_id: Option<i64>,
    restrito: bool,
}

fn segmento(nome: &str, classe: &str, id: i64) -> String {
    let base = formato::slug(nome);
    let sufixo = format!("-{classe}{id}");
    format!("{}{sufixo}", &base[..base.len().min(80 - sufixo.len())])
}

fn yaml(campos: &serde_json::Map<String, serde_json::Value>, texto: &str) -> String {
    use std::fmt::Write;
    let mut saida = String::from("---\n");
    for (chave, valor) in campos {
        write!(saida, "{chave}: ").unwrap();
        // Escapes JSON também são YAML. Escape ainda os separadores que o YAML dobra.
        for c in valor.to_string().chars() {
            if matches!(
                c,
                '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}'
            ) {
                write!(saida, "\\u{:04x}", c as u32).unwrap();
            } else {
                saida.push(c);
            }
        }
        saida.push('\n');
    }
    saida.push_str("---\n");
    saida.push_str(texto);
    saida
}

async fn motivo(
    estado: &Estado,
    texto: &str,
    protegido: bool,
) -> Result<Option<&'static str>, Erro> {
    if let Some((_, motivo)) = barrado_no_texto(texto) {
        return Ok(Some(motivo));
    }
    Ok((protegido && tem_senha(estado, texto).await?).then_some("senha cadastrada"))
}

async fn nome_seguro(
    estado: &Estado,
    nome: String,
    (pai, classe, id): (&str, &str, i64),
    protegido: bool,
    avisos: &mut String,
) -> Result<(String, String), Erro> {
    use std::fmt::Write;
    let segmento_original = segmento(&nome, classe, id);
    for texto in [&nome, &segmento_original] {
        if let Some(razao) = motivo(estado, texto, protegido).await? {
            let neutro = format!("sem-nome-{classe}{id}");
            writeln!(avisos, "{pai}/{neutro}: nome substituído ({razao})").unwrap();
            return Ok((neutro.clone(), neutro));
        }
    }
    Ok((nome, segmento_original))
}

async fn arvore(
    estado: &Estado,
    sessao: Option<&Sessao>,
    mut gravar: impl FnMut(&str, &[u8]) -> Result<(), Erro> + Send,
) -> Result<usize, Erro> {
    let mut tx = estado.cfg.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let visao = match sessao {
        Some(sessao) => Some(Visao::ler(&mut tx, sessao).await?),
        None => None,
    };
    if visao.as_ref().is_some_and(|v| v.agente) {
        return Err(Erro::Proibido);
    }
    let terminal = visao.is_none();
    let tem_impressoes: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM segredos WHERE cardinality(impressoes) > 0)",
    )
    .fetch_one(&mut *tx)
    .await?;
    let teto = if terminal {
        i64::MAX - 1
    } else {
        ITENS_ZIP as i64
    };
    let grupos: Vec<Grupo> = sqlx::query_as(
        "SELECT id, nome, espaco, pai_id, quem_ve(id, NULL) IS NOT NULL AS restrito
         FROM categorias WHERE ($1::bigint[] IS NULL OR id = ANY($1)) AND apagada_em IS NULL
         ORDER BY pai_id NULLS FIRST, id LIMIT $2",
    )
    .bind(visao.as_ref().map(|v| v.categorias.as_slice()))
    .bind(teto + 1)
    .fetch_all(&mut *tx)
    .await?;
    if grupos.len() as u64 > teto as u64 {
        return Err(Erro::Limite);
    }
    let mut caminhos: HashMap<i64, String> = HashMap::new();
    let mut restritos = String::new();
    let mut avisos = String::new();
    let mut puladas = 0;
    for espaco in ["humanos/", "ia/"] {
        gravar(espaco, &[])?;
    }
    for grupo in grupos {
        let espaco = if grupo.espaco == "ia" {
            "ia"
        } else {
            "humanos"
        };
        let pai = match grupo.pai_id {
            Some(id) => caminhos
                .get(&id)
                .map(String::as_str)
                .ok_or(Erro::Interno("subgrupo sem grupo na exportação".into()))?,
            None => espaco,
        };
        let (nome, segmento) = nome_seguro(
            estado,
            grupo.nome,
            (pai, "g", grupo.id),
            tem_impressoes,
            &mut avisos,
        )
        .await?;
        let pasta = format!("{pai}/{segmento}");
        if terminal && grupo.restrito {
            restritos.push_str(&pasta);
            restritos.push('\n');
        }
        let canais: Vec<(i64, String, bool)> = sqlx::query_as(
            "SELECT id, nome, quem_ve(NULL, id) IS NOT NULL FROM canais
             WHERE categoria_id = $1 AND ($2::bigint[] IS NULL OR id = ANY($2)) ORDER BY ordem, id LIMIT $3",
        )
        .bind(grupo.id)
        .bind(visao.as_ref().map(|v| v.canais.as_slice()))
        .bind(teto + 1)
        .fetch_all(&mut *tx)
        .await?;
        if canais.len() as u64 > teto as u64 {
            return Err(Erro::Limite);
        }
        let mut manifesto = Manifesto {
            formato: FORMATO_TUDO.into(),
            nome: format!("tudo-{espaco}-{}", grupo.id),
            grupo: nome,
            canais: Vec::new(),
            criado_em: String::new(),
        };
        for (id, nome, restrito) in canais {
            let (nome, canal) =
                nome_seguro(estado, nome, (&pasta, "c", id), tem_impressoes, &mut avisos).await?;
            let prefixo = format!("{pasta}/{canal}");
            gravar(&format!("{prefixo}/"), &[])?;
            if terminal && restrito && espaco == "humanos" {
                restritos.push_str(&prefixo);
                restritos.push('\n');
            }
            puladas += exportar_canal(
                estado,
                &mut tx,
                id,
                (espaco, &pasta, &prefixo),
                (tem_impressoes, visao.as_ref().map(|v| v.canais.as_slice())),
                (&mut avisos, &mut gravar),
            )
            .await?;
            manifesto.canais.push(Pasta { pasta: canal, nome });
        }
        let dados = serde_json::to_vec_pretty(&manifesto).expect("manifesto serializável");
        if dados.len() as u64 > TAMANHO {
            return Err(Erro::Limite);
        }
        gravar(&format!("{pasta}/pacote.json"), &dados)?;
        caminhos.insert(grupo.id, pasta);
    }
    if terminal {
        gravar("restritos.txt", restritos.as_bytes())?;
    }
    gravar("avisos.txt", avisos.as_bytes())?;
    tx.commit().await?;
    Ok(puladas)
}

async fn exportar_canal(
    estado: &Estado,
    tx: &mut PgConnection,
    canal: i64,
    (espaco, pasta, prefixo): (&str, &str, &str),
    (tem_impressoes, canais): (bool, Option<&[i64]>),
    (avisos, gravar): (
        &mut String,
        &mut impl FnMut(&str, &[u8]) -> Result<(), Erro>,
    ),
) -> Result<usize, Erro> {
    use std::fmt::Write;
    let mut anterior = 0;
    let mut puladas = 0;
    'paginas: loop {
        let achado: Option<(i64, serde_json::Value, Option<String>)> = sqlx::query_as(
            "SELECT d.id, jsonb_build_object(
                     'titulo', r.titulo, 'tipo', d.tipo, 'descricao', d.descricao, 'espaco', $3::text,
                     'estado', CASE WHEN d.arquivado_em IS NOT NULL THEN 'arquivado'
                                    WHEN $3 = 'ia' THEN d.estado_revisao ELSE 'ativo' END,
                     'autor', a.nome, 'criado_em', d.criado_em,
                     'alterado_por', u.nome, 'alterado_em', r.criada_em, 'revisao', r.numero),
                    CASE WHEN octet_length(r.conteudo) <= $4 THEN r.conteudo END
             FROM documentos d
             JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
             JOIN usuarios a ON a.id = d.criado_por
             JOIN usuarios u ON u.id = r.autor_id
             WHERE d.canal_id = $1 AND d.id > $2 ORDER BY d.id LIMIT 1",
        )
        .bind(canal)
        .bind(anterior)
        .bind(espaco)
        .bind(500_000_i64)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id, mut campos, Some(conteudo))) = achado else {
            return if achado.is_some() {
                Err(Erro::Limite)
            } else {
                Ok(puladas)
            };
        };
        anterior = id;
        // O rótulo pode pertencer a outro canal; o marcador genérico conserva só o sentido.
        let sem_rotulos = HashMap::new();
        let texto = redigir(&conteudo, &sem_rotulos);
        if let Some(d) = campos["descricao"].as_str() {
            campos["descricao"] = json!(redigir(d, &sem_rotulos));
        }
        let titulo = campos["titulo"].as_str().expect("título no banco");
        let arquivo = segmento(titulo, "p", id);
        for campo in campos
            .as_object()
            .unwrap()
            .values()
            .filter_map(serde_json::Value::as_str)
            .chain([texto.as_str(), arquivo.as_str()])
        {
            if let Some(razao) = motivo(estado, campo, tem_impressoes).await? {
                writeln!(avisos, "{prefixo}: página {id} pulada ({razao})").unwrap();
                puladas += 1;
                continue 'paginas;
            }
        }
        campos["aliases"] = json!([titulo]);
        let texto = anexos::exportar_para(tx, id, &texto, |nome, bytes| {
            gravar(&format!("{pasta}/_imagens/{nome}"), bytes)
        })
        .await?;
        let (texto, mudancas) = links(estado, tx, canais, &texto, tem_impressoes).await?;
        if !mudancas.is_empty() {
            campos["links_lastro"] = json!(mudancas);
        }
        let caminho = format!("{prefixo}/{arquivo}.md");
        let campos = campos.as_object().unwrap();
        let arquivo = yaml(campos, &texto);
        if arquivo.len() as u64 > TAMANHO_NOTA {
            return Err(Erro::Limite);
        }
        gravar(&caminho, arquivo.as_bytes())?;
    }
}

type MudancasLinks = Vec<(usize, String)>;

async fn links(
    estado: &Estado,
    tx: &mut PgConnection,
    canais: Option<&[i64]>,
    texto: &str,
    tem_impressoes: bool,
) -> Result<(String, MudancasLinks), Erro> {
    let alvos: Vec<_> = lastro_core::wikilinks::alvos(texto)
        .iter()
        .map(|a| a.to_lowercase())
        .collect();
    if alvos.is_empty() {
        return Ok((texto.into(), Vec::new()));
    }
    let linhas: Vec<(i64, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (lower(d.titulo)) d.id, d.titulo
         FROM documentos d JOIN canais c ON c.id = d.canal_id JOIN categorias g ON g.id = c.categoria_id
         WHERE lower(d.titulo) = ANY($1) AND ($2::bigint[] IS NULL OR c.id = ANY($2))
           AND g.apagada_em IS NULL
         ORDER BY lower(d.titulo), d.id",
    ).bind(alvos).bind(canais).fetch_all(tx).await?;
    let mut arquivos = HashMap::new();
    for (id, titulo) in linhas {
        let arquivo = segmento(&titulo, "p", id);
        if motivo(estado, &arquivo, tem_impressoes).await?.is_none() {
            arquivos.insert(titulo.to_lowercase(), arquivo);
        }
    }
    Ok(ligar(texto, &arquivos))
}

fn ligar(texto: &str, arquivos: &HashMap<String, String>) -> (String, MudancasLinks) {
    let mut saida = String::new();
    let mut mudancas = Vec::new();
    let mut anterior = 0;
    for (inicio, _) in texto.match_indices("[[") {
        let inicio = inicio + 2;
        let Some((titulo, _)) = texto[inicio..].split_once("]]") else {
            break;
        };
        if titulo.contains(['[', ']', '|', '#', '\n', '\r']) {
            continue;
        }
        if let Some(arquivo) = arquivos.get(&titulo.trim().to_lowercase()) {
            saida.push_str(&texto[anterior..inicio]);
            let prefixo = format!("{arquivo}|");
            mudancas.push((saida.len(), prefixo.clone()));
            saida.push_str(&prefixo);
            anterior = inicio;
        }
    }
    saida.push_str(&texto[anterior..]);
    (saida, mudancas)
}

pub(super) fn desfazer_links(cabecalho: &str, texto: &str) -> Result<String, &'static str> {
    let mut texto = texto.to_owned();
    if let Some(mudancas) = cabecalho
        .lines()
        .find_map(|l| l.strip_prefix("links_lastro: "))
    {
        let mudancas: MudancasLinks =
            serde_json::from_str(mudancas).map_err(|_| "links_lastro inválido")?;
        for (inicio, prefixo) in mudancas.into_iter().rev() {
            let fim = inicio.saturating_add(prefixo.len());
            if texto.get(inicio..fim) == Some(prefixo.as_str()) {
                texto.replace_range(inicio..fim, "");
            }
        }
    }
    Ok(texto)
}

/// Exporta a árvore inteira numa pasta vazia, sem ler valores do cofre.
pub(super) async fn exportar(estado: &Estado, destino: &Path) -> Result<(), Falha> {
    if fs::read_dir(destino)?.next().is_some() {
        return Err("a pasta de destino precisa estar vazia".into());
    }
    let autor = if estado.cfg.local.is_some() {
        Some(sessao::autor_local(estado).await?)
    } else {
        None
    };
    let puladas = arvore(estado, None, |caminho, bytes| {
        let salvar = || -> std::io::Result<()> {
            use std::{io::Write, os::unix::fs::OpenOptionsExt};
            let alvo = destino.join(caminho);
            if caminho.ends_with('/') {
                return fs::create_dir_all(alvo);
            }
            fs::create_dir_all(alvo.parent().expect("arquivo na árvore"))?;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(alvo)?
                .write_all(bytes)
        };
        salvar().map_err(|e| Erro::Interno(e.to_string()))
    })
    .await?;
    sessao::auditar(estado, autor, "pacote.exportou_tudo", json!({})).await?;
    println!("Páginas puladas: {puladas}. Veja avisos.txt.");
    Ok(())
}

struct Vaga(i64, #[allow(dead_code)] SemaphorePermit<'static>);

impl Drop for Vaga {
    fn drop(&mut self) {
        USUARIOS.lock().unwrap().as_mut().unwrap().remove(&self.0);
    }
}

fn vaga(usuario: i64) -> Result<Vaga, Erro> {
    let vaga = EXPORTACOES.try_acquire().map_err(|_| Erro::Limite)?;
    if !USUARIOS
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert(usuario)
    {
        return Err(Erro::Limite);
    }
    Ok(Vaga(usuario, vaga))
}

fn corpo(dados: Vec<u8>, vaga: Vaga, prazo: Duration) -> axum::body::Body {
    let envio = Arc::new(Mutex::new(Some((Bytes::from(dados), vaga))));
    let fraco = Arc::downgrade(&envio);
    let fim = tokio::time::Instant::now() + prazo;
    tokio::spawn(async move {
        tokio::time::sleep_until(fim).await;
        if let Some(envio) = fraco.upgrade() {
            envio.lock().unwrap().take();
        }
    });
    axum::body::Body::from_stream(futures_util::stream::unfold(
        Some(envio),
        move |estado| async move {
            let envio = estado?;
            let mut guarda = envio.lock().unwrap();
            if tokio::time::Instant::now() >= fim {
                guarda.take();
            }
            let Some((dados, _)) = guarda.as_mut() else {
                return Some((
                    Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "envio expirado",
                    )),
                    None,
                ));
            };
            if dados.is_empty() {
                guarda.take();
                return None;
            }
            let tamanho = dados.len().min(64 * 1024);
            let bloco = Bytes::copy_from_slice(&dados.split_to(tamanho));
            drop(guarda);
            Some((Ok(bloco), Some(envio)))
        },
    ))
}

/// Baixa o conteúdo atual que a sessão ou o token de pessoa alcança.
pub(crate) async fn baixar(
    State(estado): State<Arc<Estado>>,
    eu: Autenticado,
) -> Result<Response, Erro> {
    if eu.sessao.token_id.is_some()
        && !eu.sessao.escopos.as_ref().is_some_and(|escopos| {
            ["humanos", "ia"].iter().all(|espaco| {
                escopos
                    .iter()
                    .any(|e| e == &format!("{espaco}:ler") || e == &format!("{espaco}:escrever"))
            })
        })
    {
        return Err(Erro::Proibido);
    }
    let vaga = vaga(eu.sessao.usuario)?;
    let mut zip = Zip::default();
    tokio::time::timeout(Duration::from_secs(45), async {
        arvore(&estado, Some(&eu.sessao), |nome, dados| {
            zip.incluir(nome, dados)
        })
        .await?;
        sessao::auditar(
            &estado,
            Some(eu.sessao.usuario),
            "pacote.exportou_tudo",
            eu.sessao
                .token_id
                .map_or_else(|| json!({}), |id| json!({"token_id": id})),
        )
        .await
    })
    .await
    .map_err(|_| Erro::Limite)??;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"lastro.zip\"",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        corpo(zip.fechar(), vaga, Duration::from_secs(60)),
    )
        .into_response())
}

#[derive(Default)]
struct Zip {
    dados: Vec<u8>,
    indice: Vec<u8>,
    itens: u16,
}

impl Zip {
    /// ZIP clássico, sem compressão. Os tetos cabem em todos os campos do formato.
    fn incluir(&mut self, nome: &str, dados: &[u8]) -> Result<(), Erro> {
        let nome = nome.as_bytes();
        if usize::from(self.itens) == ITENS_ZIP
            || self.dados.len() + self.indice.len() + dados.len() + 2 * nome.len() + 98 > LIMITE_ZIP
        {
            return Err(Erro::Limite);
        }
        let posicao = self.dados.len() as u32;
        let tamanho = dados.len() as u32;
        let crc = crc32fast::hash(dados);
        let comum = [
            &20u16.to_le_bytes()[..], // versão necessária
            &0x0800u16.to_le_bytes(), // nomes UTF-8
            &[0, 0, 0, 0, 33, 0],     // sem compressão, 1980-01-01
            &crc.to_le_bytes(),
            &tamanho.to_le_bytes(),
            &tamanho.to_le_bytes(),
            &(nome.len() as u16).to_le_bytes(),
            &[0, 0], // sem campo extra
        ];
        self.dados.extend_from_slice(b"PK\x03\x04");
        self.indice.extend_from_slice(b"PK\x01\x02\x14\x00");
        for campo in comum {
            self.dados.extend_from_slice(campo);
            self.indice.extend_from_slice(campo);
        }
        self.dados.extend_from_slice(nome);
        self.dados.extend_from_slice(dados);
        self.indice.extend_from_slice(&[0; 10]); // comentário, disco e atributos
        self.indice.extend_from_slice(&posicao.to_le_bytes());
        self.indice.extend_from_slice(nome);
        self.itens += 1;
        Ok(())
    }

    fn fechar(mut self) -> Vec<u8> {
        let posicao = self.dados.len() as u32;
        let tamanho = self.indice.len() as u32;
        self.dados.append(&mut self.indice);
        self.dados.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
        for _ in 0..2 {
            self.dados.extend_from_slice(&self.itens.to_le_bytes());
        }
        self.dados.extend_from_slice(&tamanho.to_le_bytes());
        self.dados.extend_from_slice(&posicao.to_le_bytes());
        self.dados.extend_from_slice(&[0, 0]);
        self.dados
    }
}

/// Importa cada grupo da árvore no espaço de origem, com a política explícita para Humanos.
pub(super) async fn importar(estado: &Estado, raiz: &Path, quem: &str) -> Result<(), Falha> {
    for (pasta, espaco, quem) in [("humanos", "humano", Some(quem)), ("ia", "ia", None)] {
        let pasta = raiz.join(pasta);
        // Armazenamento de objetos pode omitir uma pasta sem arquivos.
        if raiz.join(".concluida").is_file() && !pasta.exists() {
            continue;
        }
        for grupo in subpastas(&pasta)? {
            let id = importar_pacote(estado, &grupo, true, quem, espaco, false, Some(None)).await?;
            for sub in subpastas(&grupo)? {
                if sub.join("pacote.json").symlink_metadata().is_ok() {
                    importar_pacote(estado, &sub, true, None, espaco, false, Some(Some(id)))
                        .await?;
                }
            }
        }
    }
    Ok(())
}

fn subpastas(raiz: &Path) -> Result<Vec<std::path::PathBuf>, Falha> {
    if !fs::symlink_metadata(raiz)?.is_dir() {
        return Err("esperada uma pasta real".into());
    }
    let mut pastas = Vec::new();
    for entrada in fs::read_dir(raiz)? {
        let entrada = entrada?;
        let tipo = entrada.file_type()?;
        if tipo.is_symlink() {
            return Err("a exportação contém link simbólico".into());
        }
        if tipo.is_dir() {
            pastas.push(entrada.path());
        }
    }
    pastas.sort();
    Ok(pastas)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[tokio::test]
    async fn prazo_libera_vaga_sem_ler_corpo() {
        let usuario = -42;
        let parado = corpo(vec![1], vaga(usuario).unwrap(), Duration::from_millis(5));
        assert!(matches!(vaga(usuario), Err(Erro::Limite)));
        tokio::time::sleep(Duration::from_millis(30)).await;
        let nova = vaga(usuario).unwrap();
        assert!(axum::body::to_bytes(parado, 100).await.is_err());
        drop(nova);
    }

    #[test]
    fn link_retorna_ao_texto_original() {
        let original = "Á [[Guia]] [[guia-p12|Guia]]";
        let (texto, mudancas) = ligar(
            original,
            &HashMap::from([("guia".into(), "guia-p12".into())]),
        );
        assert_eq!(texto, "Á [[guia-p12|Guia]] [[guia-p12|Guia]]");
        assert_eq!(
            desfazer_links(&format!("links_lastro: {}", json!(mudancas)), &texto).unwrap(),
            original
        );
    }

    #[test]
    fn zip_sem_compressao() {
        let mut zip = Zip::default();
        zip.incluir("ia/", &[]).unwrap();
        zip.incluir("ia/guia.md", b"123456789").unwrap();
        let dados = zip.fechar();
        let fim = dados.len() - 22;
        assert_eq!(&dados[fim..fim + 4], b"PK\x05\x06");
        assert_eq!(&dados[fim + 10..fim + 12], &2u16.to_le_bytes());
        let indice = u32::from_le_bytes(dados[fim + 16..fim + 20].try_into().unwrap()) as usize;
        let segunda = indice + 46 + "ia/".len();
        assert_eq!(&dados[segunda..segunda + 4], b"PK\x01\x02");
        assert_eq!(
            &dados[segunda + 16..segunda + 20],
            &0xcbf43926u32.to_le_bytes()
        );
        let nota =
            u32::from_le_bytes(dados[segunda + 42..segunda + 46].try_into().unwrap()) as usize;
        assert_eq!(&dados[nota..nota + 4], b"PK\x03\x04");
        assert_eq!(&dados[nota + 30..indice], b"ia/guia.md123456789");

        let mut cheio = Zip {
            itens: ITENS_ZIP as u16,
            ..Zip::default()
        };
        assert!(matches!(cheio.incluir("nota.md", b""), Err(Erro::Limite)));
    }

    #[test]
    fn caminhos_e_cabecalho() {
        let nomes = ["../../", "A/B", "A b", "A Bé", "a bé", "A Bé"];
        let caminhos: HashSet<_> = nomes
            .iter()
            .enumerate()
            .map(|(i, nome)| {
                let pasta = segmento(nome, "g", i as i64);
                assert!(formato::nome_valido(&pasta));
                pasta
            })
            .collect();
        assert_eq!(caminhos.len(), nomes.len());
        let campos =
            json!({ "titulo": "  # \"sim\": NÃO\u{85} ", "tipo": "doc", "descricao": null });
        let nota = yaml(campos.as_object().unwrap(), "Veja [[Título]].\n---\n");
        let (cabecalho, texto, _) = formato::ler_exportacao(&nota).unwrap();
        assert_eq!(cabecalho.titulo, campos["titulo"]);
        assert_eq!(texto, "Veja [[Título]].\n---\n");
    }
}
