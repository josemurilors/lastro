//! `lastro conversor`: o contêiner que transforma Markdown, EPUB e PDF em capítulos
//! (docs/importar-livros.md). Sem banco, cofre nem segredo: recebe os bytes e devolve JSON.
//! O arquivo é entrada hostil: cada um é convertido num processo próprio, com prazo e memória.

#[path = "conversor_epub.rs"]
mod epub;
#[path = "conversor_pdf.rs"]
mod pdf;
#[cfg(test)]
#[path = "testes_conversor.rs"]
mod testes;

use std::{
    io::{Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use lastro_core::secoes;
use pulldown_cmark::{Event, Parser, Tag};
use serde::{Deserialize, Serialize};

use crate::Falha;

const PRAZO_SEGUNDOS: u32 = 180;
/// Por processo; o contêiner inteiro tem 1 GB (docker-compose.yml).
const MEMORIA: u64 = 768 * 1024 * 1024;
const MARKDOWN: usize = 20 * 1024 * 1024;
const CAPITULOS: usize = 1000;
const CAPITULO: usize = 256 * 1024;
const SECAO: usize = 8 * 1000;
/// Arquivos admitidos ao mesmo tempo, contando o que está em conversão.
const FILA: usize = 5;
const PRAZO_ENVIO: Duration = Duration::from_secs(60);

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Livro {
    /// Nome do livro e autor, quando o arquivo os traz.
    pub(crate) titulo: Option<String>,
    pub(crate) autor: Option<String>,
    pub(crate) capitulos: Vec<Capitulo>,
    pub(crate) avisos: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Capitulo {
    pub(crate) titulo: String,
    pub(crate) texto: String,
    pub(crate) descricao: String,
    pub(crate) avisos: Vec<String>,
}

/// O que cada formato entrega: o texto corrido e onde começa cada capítulo.
/// `\u{2}N\u{3}` no texto marca o começo da página N do PDF.
#[derive(Default)]
struct Bruto {
    titulo: String,
    autor: String,
    texto: String,
    cortes: Vec<(usize, String)>,
    avisos: Vec<String>,
    /// Avisos com o lugar, para o capítulo saber o que ficou de fora dele.
    locais: Vec<(usize, &'static str)>,
}

impl Bruto {
    fn avisar(&mut self, aviso: &str) {
        if !self.avisos.iter().any(|a| a == aviso) {
            self.avisos.push(aviso.into());
        }
    }

    /// `avisar` marcando também o ponto atual do texto.
    fn avisar_aqui(&mut self, aviso: &'static str) {
        self.locais.push((self.texto.len(), aviso));
        self.avisar(aviso);
    }
}

/// Tira controles (inclusive os das marcas de página) de texto vindo do arquivo.
fn limpo(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
}

/// Uma linha só, sem pontas, até 200 caracteres.
pub(crate) fn titulo_limpo(s: &str) -> String {
    let s: String = limpo(s).collect();
    let junto = s.split_whitespace().collect::<Vec<_>>().join(" ");
    junto.chars().take(200).collect()
}

/// Impede `||senha||` (fora de cerca, como `ocultos::achar`) e `{{secret:id}}` (em qualquer
/// lugar) com um espaço de largura zero: o texto continua legível.
pub(crate) fn quebrar_marcas(texto: &str) -> String {
    let mut cerca = None;
    let mut saida = String::with_capacity(texto.len());
    for linha in texto.split_inclusive('\n') {
        let dentro = linha.trim_start();
        if let Some(c) = ['`', '~']
            .into_iter()
            .find(|&c| dentro.starts_with(&String::from(c).repeat(3)))
        {
            cerca = match cerca {
                None => Some(c),
                Some(aberta) if aberta == c => None,
                outra => outra,
            };
            saida.push_str(linha);
        } else if cerca.is_some() {
            saida.push_str(linha);
        } else {
            let mut linha = linha.to_string();
            while linha.contains("||") {
                linha = linha.replace("||", "|\u{200b}|");
            }
            saida.push_str(&linha);
        }
    }
    let mut partes = saida.split("{secret");
    let mut pronto = partes.next().unwrap_or_default().to_string();
    for p in partes {
        pronto.push('{');
        if p.trim_start_matches('\\').starts_with(':') {
            pronto.push('\u{200b}');
        }
        pronto.push_str("secret");
        pronto.push_str(p);
    }
    pronto
}

/// Onde o CommonMark lê código: lá dentro tudo é literal.
fn codigo(texto: &str) -> Vec<Range<usize>> {
    Parser::new(texto)
        .into_offset_iter()
        .filter(|(e, _)| matches!(e, Event::Code(_) | Event::Start(Tag::CodeBlock(_))))
        .map(|(_, faixa)| faixa)
        .collect()
}

/// Barra invertida no que abriria HTML, imagem, ligação que não seja web, definição de
/// referência ou entidade.
fn escapar(texto: &str, codigo: &[Range<usize>]) -> String {
    let mut saida = String::with_capacity(texto.len());
    let (mut anterior, mut barras, mut i_codigo) = (' ', 0, 0);
    for (i, c) in texto.char_indices() {
        while codigo.get(i_codigo).is_some_and(|f| f.end <= i) {
            i_codigo += 1;
        }
        let resto = &texto[i + c.len_utf8()..];
        let ativo = match c {
            '<' => true,
            '[' => anterior == '!',
            '(' => {
                anterior == ']'
                    && !["http://", "https://", "mailto:"]
                        .iter()
                        .any(|p| resto.starts_with(p))
            }
            ':' => anterior == ']',
            '&' => resto.starts_with(|c: char| c == '#' || c.is_ascii_alphabetic()),
            _ => false,
        };
        if ativo && barras % 2 == 0 && !codigo.get(i_codigo).is_some_and(|f| f.contains(&i)) {
            saida.push('\\');
        }
        saida.push(c);
        barras = if c == '\\' { barras + 1 } else { 0 };
        anterior = c;
    }
    saida
}

/// O texto do livro é dado: nunca imagem, anexo, segredo ou HTML no Lastro.
pub(crate) fn neutralizar(texto: &str) -> String {
    let mut texto = quebrar_marcas(texto);
    // Escapar muda a leitura (um HTML deixa de esconder uma crase): repete até parar.
    for _ in 0..8 {
        let novo = escapar(&texto, &codigo(&texto));
        if novo == texto {
            return texto;
        }
        texto = novo;
    }
    escapar(&texto, &[])
}

/// Para comparar títulos: só letras e números, minúsculos.
fn chave(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn nivel(secao: &str) -> usize {
    secao
        .trim_start_matches(' ')
        .bytes()
        .take_while(|&b| b == b'#')
        .count()
}

/// Tira o título repetido do começo e leva os títulos internos para os níveis 2 e 3.
fn internos(corpo: &str, titulo: &str) -> String {
    let secoes = secoes::cortar(corpo);
    let mut repetido = false;
    let primeira = secoes
        .iter()
        .position(|s| !sem_marcas(s.texto).trim().is_empty());
    let menor = secoes
        .iter()
        .enumerate()
        .filter(|&(i, s)| {
            nivel(s.texto) > 0
                && !(Some(i) == primeira && chave(&sem_marcas(s.titulo)) == chave(titulo))
        })
        .map(|(_, s)| nivel(s.texto))
        .min()
        .unwrap_or(0);
    let mut saida = String::new();
    for (i, s) in secoes.iter().enumerate() {
        let n = nivel(s.texto);
        if n == 0 {
            saida.push_str(s.texto);
            continue;
        }
        let (linha, resto) = s.texto.split_once('\n').unwrap_or((s.texto, ""));
        if !repetido && Some(i) == primeira && chave(&sem_marcas(s.titulo)) == chave(titulo) {
            repetido = true;
            // A marca de página que estiver na linha do título não se perde.
            saida.extend(marcas(linha).map(|p| format!("\u{2}{p}\u{3}")));
        } else {
            saida.push_str(if n == menor { "## " } else { "### " });
            saida.push_str(linha.trim_start_matches([' ', '#']));
            saida.push('\n');
        }
        saida.push_str(resto);
    }
    saida
}

fn marcas(s: &str) -> impl Iterator<Item = u32> + '_ {
    s.split('\u{2}')
        .skip(1)
        .filter_map(|p| p.split_once('\u{3}')?.0.parse().ok())
}

fn sem_marcas(s: &str) -> String {
    let mut partes = s.split('\u{2}');
    let mut saida = partes.next().unwrap_or_default().to_string();
    for p in partes {
        saida.push_str(p.split_once('\u{3}').map_or(p, |x| x.1));
    }
    saida
}

/// Divide um capítulo em partes de até 256 KB, nas seções; trecho longo sem título ganha um.
/// `pagina` é a última vista antes do capítulo (0: sem páginas). Devolve (texto, títulos).
fn dividir(corpo: &str, mut pagina: u32) -> Vec<(String, Vec<String>)> {
    let mut partes: Vec<(String, Vec<String>)> = vec![Default::default()];
    let mut numero = 1;
    for s in secoes::cortar(corpo) {
        // shortcut: um bloco de código com mais de 8 KB ganha o título dentro dele.
        for (i, trecho) in secoes::partes(s.texto, SECAO).enumerate() {
            let primeira = match marcas(trecho).next() {
                Some(p) if trecho.starts_with('\u{2}') || pagina == 0 => p,
                _ => pagina,
            };
            pagina = marcas(trecho).last().unwrap_or(pagina);
            let mut bloco = String::new();
            if i > 0 {
                numero += 1;
                bloco = match (primeira, pagina) {
                    (0, _) => format!("\n\n### Parte {numero}\n\n"),
                    (a, b) if a == b => format!("\n\n### Página {a}\n\n"),
                    (a, b) => format!("\n\n### Páginas {a} a {b}\n\n"),
                };
            }
            bloco.push_str(&sem_marcas(trecho));
            if partes
                .last()
                .is_some_and(|p| p.0.len() + bloco.len() > CAPITULO)
            {
                partes.push(Default::default());
            }
            let parte = partes.last_mut().expect("nunca vazia");
            parte.0.push_str(&bloco);
            if i == 0 && nivel(s.texto) > 0 {
                parte.1.push(titulo_limpo(&sem_marcas(s.titulo)));
            }
        }
    }
    partes
}

/// Uma linha de até 160 bytes: os títulos das seções; sem eles, a primeira frase.
pub(crate) fn descrever(titulos: &[String], texto: &str) -> String {
    let mut d = titulos.join("; ");
    if d.is_empty() {
        let linha = texto
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with(['#', '\x60', '~', '|']))
            .unwrap_or_default();
        let fim = linha
            .match_indices(['.', '!', '?'])
            .find(|&(i, _)| linha[i + 1..].starts_with(' '))
            .map_or(linha.len(), |(i, _)| i + 1);
        d = linha[..fim].to_string();
    }
    if d.len() > 160 {
        d.truncate(d.floor_char_boundary(157));
        d.push('…');
    }
    d
}

/// Só títulos e linhas em branco.
fn vazio(corpo: &str) -> bool {
    sem_marcas(corpo)
        .lines()
        .all(|l| l.trim().is_empty() || l.starts_with('#'))
}

fn montar(mut bruto: Bruto) -> Result<Livro, String> {
    let texto = &bruto.texto;
    if texto.len() > MARKDOWN {
        return Err("o texto passa de 20 MB".into());
    }
    // Um deslocamento errado não pode derrubar o fatiamento.
    for c in &mut bruto.cortes {
        c.0 = texto.floor_char_boundary(c.0);
    }
    bruto.cortes.sort_by_key(|c| c.0);
    let inicio = bruto.cortes.first().map_or(texto.len(), |c| c.0);
    // O trecho antes do primeiro capítulo não tem título próprio.
    let sem_nome = !sem_marcas(&texto[..inicio]).trim().is_empty();
    if sem_nome {
        let nome = if bruto.cortes.is_empty() {
            "Texto"
        } else {
            "Início"
        };
        bruto.cortes.insert(0, (0, nome.into()));
    }
    let livro = titulo_limpo(&bruto.titulo);
    let mut capitulos = Vec::new();
    let mut pendentes: Vec<String> = Vec::new();
    let mut avisos_do_livro = bruto.avisos;
    let mut pagina = 0;
    for (i, (de, titulo)) in bruto.cortes.iter().enumerate() {
        let ate = bruto.cortes.get(i + 1).map_or(texto.len(), |c| c.0);
        // A marca antes do primeiro corte vale para o que vem depois.
        pagina = marcas(&texto[..*de]).last().unwrap_or(pagina);
        let trecho = &texto[*de..ate];
        let auto = sem_nome && i == 0;
        let titulo = titulo_limpo(titulo);
        if vazio(trecho) {
            let limpo = sem_marcas(trecho);
            if auto {
                pendentes.extend(
                    secoes::cortar(&limpo)
                        .iter()
                        .map(|s| titulo_limpo(s.titulo))
                        .filter(|t| !t.is_empty() && chave(t) != chave(&livro)),
                );
            } else if limpo.trim().is_empty() {
                avisos_do_livro.push(format!("sem texto, ficou de fora: {titulo}"));
            } else {
                pendentes.push(titulo);
            }
            continue;
        }
        let mut titulo = if titulo.is_empty() {
            "Sem título".into()
        } else {
            titulo
        };
        let corpo = internos(trecho, &titulo);
        let mut avisos: Vec<String> = bruto
            .locais
            .iter()
            .filter(|l| l.0 >= *de && l.0 < ate)
            .map(|l| l.1.into())
            .collect();
        avisos.sort();
        avisos.dedup();
        if !pendentes.is_empty() {
            let juntos = pendentes.join(": ");
            let aviso = format!("título sem texto juntado ao capítulo seguinte: {juntos}");
            avisos.push(aviso.clone());
            avisos_do_livro.push(aviso);
            titulo = titulo_limpo(&format!("{juntos}: {titulo}"));
            pendentes.clear();
        }
        let titulo = quebrar_marcas(&titulo);
        let mut n = 0;
        for (parte, titulos) in dividir(&corpo, pagina) {
            let parte = parte.trim();
            if parte.is_empty() {
                continue;
            }
            let descricao = quebrar_marcas(&descrever(&titulos, parte));
            // O escape pode engordar a parte: corta de novo, e confere cada pedaço.
            let inteira = neutralizar(parte);
            for pedaco in secoes::partes(&inteira, CAPITULO - 4096) {
                n += 1;
                capitulos.push(Capitulo {
                    descricao: descricao.clone(),
                    titulo: match n {
                        1 => titulo.clone(),
                        n => format!("{titulo} (parte {n})"),
                    },
                    texto: neutralizar(pedaco),
                    avisos: avisos.clone(),
                });
            }
        }
        if capitulos.len() > CAPITULOS {
            return Err("o livro passa de 1.000 páginas do Lastro".into());
        }
    }
    if capitulos.is_empty() {
        return Err("não há texto no arquivo".into());
    }
    if !pendentes.is_empty() {
        avisos_do_livro.push(format!(
            "títulos sem texto ficaram de fora: {}",
            pendentes.join(": ")
        ));
    }
    let ficha = |s: &str| Some(quebrar_marcas(&titulo_limpo(s))).filter(|s| !s.is_empty());
    Ok(Livro {
        titulo: ficha(&bruto.titulo),
        autor: ficha(&bruto.autor),
        capitulos,
        avisos: avisos_do_livro,
    })
}

/// Títulos de nível 1 são os capítulos; se só houver um, os de nível 2. Imagens saem.
fn markdown(texto: &str) -> Bruto {
    let mut b = Bruto::default();
    let texto: String = limpo(texto.trim_start_matches('\u{feff}')).collect();
    let mut fim = 0;
    for (evento, faixa) in Parser::new(&texto).into_offset_iter() {
        if matches!(evento, Event::Start(Tag::Image { .. })) && faixa.start >= fim {
            b.texto.push_str(&texto[fim..faixa.start]);
            b.avisar_aqui("imagens ficaram de fora");
            fim = faixa.end;
        }
    }
    b.texto.push_str(&texto[fim..]);
    let secoes = secoes::cortar(&b.texto);
    let de_nivel = |n| secoes.iter().filter(|s| nivel(s.texto) == n).count();
    // Um só título de nível 1 é o nome do livro.
    if de_nivel(1) == 1 {
        let unico = secoes.iter().find(|s| nivel(s.texto) == 1);
        b.titulo = unico.map(|s| s.titulo.to_string()).unwrap_or_default();
    }
    let alvo = match (de_nivel(1), de_nivel(2)) {
        (0 | 1, 1..) => 2,
        _ => 1,
    };
    let mut posicao = 0;
    let mut cortes = Vec::new();
    for s in &secoes {
        if nivel(s.texto) == alvo {
            cortes.push((posicao, s.titulo.to_string()));
        }
        posicao += s.texto.len();
    }
    b.cortes = cortes;
    b
}

fn inteiro(caminho: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(caminho).map_err(|_| "não consegui ler o arquivo".into())
}

/// O tipo é o do conteúdo, nunca o do nome.
fn converter(caminho: &Path) -> Result<Livro, String> {
    let mut comeco = [0; 5];
    let abrir = || std::fs::File::open(caminho).map_err(|_| "não consegui ler o arquivo");
    let n = abrir()?
        .read(&mut comeco)
        .map_err(|_| "não consegui ler o arquivo")?;
    let bruto = match &comeco[..n] {
        [b'%', b'P', b'D', b'F', b'-'] => pdf::ler(caminho)?,
        [b'P', b'K', 3, 4, ..] => epub::ler(inteiro(caminho)?)?,
        _ => {
            let bytes = inteiro(caminho)?;
            let texto = String::from_utf8(bytes)
                .ok()
                .filter(|t| !t.contains('\0') && !parece_html(t))
                .ok_or("formato não reconhecido: envie Markdown, EPUB ou PDF")?;
            markdown(&texto)
        }
    };
    montar(bruto)
}

fn parece_html(texto: &str) -> bool {
    let comeco: String = texto
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(9)
        .collect::<String>()
        .to_ascii_lowercase();
    ["<!doctype", "<html", "<?xml", "<svg"]
        .iter()
        .any(|p| comeco.starts_with(p))
}

/// Resposta do processo filho e do serviço quando o arquivo é recusado.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Saida {
    Livro(Livro),
    Erro { erro: String },
}

/// `lastro converter-arquivo <caminho>`: o processo filho, um por arquivo.
pub(crate) fn processo(caminho: &str) -> Result<(), Falha> {
    let saida = match converter(Path::new(caminho)) {
        Ok(livro) => Saida::Livro(livro),
        Err(erro) => Saida::Erro { erro },
    };
    std::io::stdout().write_all(&serde_json::to_vec(&saida)?)?;
    Ok(())
}

/// Roda `comando` com prazo e memória limitados. O `timeout` mata o grupo de processos, e com
/// ele o `pdftohtml` que o filho tiver aberto.
fn limitado(comando: &[&std::ffi::OsStr], segundos: u32) -> Result<Vec<u8>, String> {
    let saida = Command::new("timeout")
        .args(["-s", "KILL", &segundos.to_string(), "prlimit", "--core=0"])
        .arg(format!("--as={MEMORIA}"))
        .arg("--")
        .args(comando)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("o conversor não conseguiu abrir o processo: {e}"))?;
    if !saida.status.success() {
        return Err("a conversão passou do tempo ou da memória permitidos".into());
    }
    Ok(saida.stdout)
}

struct Servico {
    maximo: usize,
    prazo_envio: Duration,
    /// Quem não cabe na fila é recusado sem esperar.
    fila: Arc<tokio::sync::Semaphore>,
    /// Um arquivo por vez; o corpo só é lido depois da vez.
    vez: Arc<tokio::sync::Mutex<()>>,
    converter: fn(&Path) -> Result<Vec<u8>, String>,
}

impl Servico {
    fn novo(maximo: usize) -> Self {
        Self {
            maximo,
            prazo_envio: PRAZO_ENVIO,
            fila: Arc::new(tokio::sync::Semaphore::new(FILA)),
            vez: Default::default(),
            converter: em_processo,
        }
    }
}

/// Um arquivo só deste pedido, apagado na saída qualquer que seja.
struct Temporario(PathBuf);

impl Temporario {
    fn novo(bytes: &[u8]) -> std::io::Result<Self> {
        static PROXIMO: AtomicU64 = AtomicU64::new(0);
        let n = PROXIMO.fetch_add(1, Ordering::Relaxed);
        let este = Self(std::env::temp_dir().join(format!("arquivo-{}-{n}", std::process::id())));
        std::fs::File::create_new(&este.0)?.write_all(bytes)?;
        Ok(este)
    }
}

impl Drop for Temporario {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn em_processo(caminho: &Path) -> Result<Vec<u8>, String> {
    let eu = std::env::current_exe().map_err(|e| e.to_string())?;
    limitado(
        &[
            eu.as_os_str(),
            "converter-arquivo".as_ref(),
            caminho.as_os_str(),
        ],
        PRAZO_SEGUNDOS,
    )
}

/// Processos órfãos: o que saiu do grupo com `setsid` escapa do prazo e é adotado pelo init.
/// Só dentro do contêiner, com o init do Compose de pai; fora dele, `ppid 1` é o sistema todo.
fn orfaos() -> Vec<String> {
    let eu = std::process::id().to_string();
    let Ok(pasta) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    pasta
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|pid| pid.bytes().all(|b| b.is_ascii_digit()) && *pid != eu)
        .filter(|pid| {
            // `pid (nome) estado ppid …`; o nome pode ter parênteses.
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let mut campos = stat.rsplit_once(')').map_or("", |s| s.1).split_whitespace();
            campos.next().is_some_and(|estado| estado != "Z") && campos.next() == Some("1")
        })
        .collect()
}

fn varrer() {
    if std::os::unix::process::parent_id() != 1 || !Path::new("/.dockerenv").exists() {
        return;
    }
    // Quem tinha filhos os entrega ao init ao morrer: repete até sobrar nada.
    for _ in 0..20 {
        let vivos = orfaos();
        if vivos.is_empty() {
            return;
        }
        let _ = Command::new("sh")
            .args(["-c", "kill -9 \"$@\"", "sh"])
            .args(&vivos)
            .status();
        std::thread::sleep(Duration::from_millis(20));
    }
    // Se multiplicam mais rápido do que morrem: o serviço sai, depois de responder, e o Compose
    // o sobe limpo.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        std::process::exit(1);
    });
}

async fn receber(State(s): State<Arc<Servico>>, corpo: Body) -> (StatusCode, Json<Saida>) {
    let erro = |status, erro: &str| (status, Json(Saida::Erro { erro: erro.into() }));
    let Ok(lugar) = s.fila.clone().try_acquire_owned() else {
        return erro(
            StatusCode::SERVICE_UNAVAILABLE,
            "o conversor está ocupado: a fila de 5 arquivos está cheia",
        );
    };
    let vez = s.vez.clone().lock_owned().await;
    let bytes = match tokio::time::timeout(s.prazo_envio, to_bytes(corpo, s.maximo)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            return erro(
                StatusCode::PAYLOAD_TOO_LARGE,
                "o arquivo passa do limite de tamanho ou chegou incompleto",
            );
        }
        Err(_) => return erro(StatusCode::REQUEST_TIMEOUT, "o envio demorou demais"),
    };
    let converter = s.converter;
    let feito = tokio::task::spawn_blocking(move || {
        // Vão junto com o trabalho: se quem pediu desistir, a vaga só abre quando ele acabar.
        let _vaga = (lugar, vez);
        let arquivo = Temporario::novo(&bytes).map_err(|_| "não consegui guardar o arquivo")?;
        drop(bytes);
        let saida = converter(&arquivo.0);
        // Ainda com a vez: nada do próximo arquivo está rodando.
        varrer();
        saida
    })
    .await;
    let saida = match feito {
        Ok(Ok(bytes)) => serde_json::from_slice::<Saida>(&bytes).ok(),
        Ok(Err(m)) => return erro(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Err(_) => None,
    };
    match saida {
        Some(s @ Saida::Livro(_)) => (StatusCode::OK, Json(s)),
        Some(s) => (StatusCode::UNPROCESSABLE_ENTITY, Json(s)),
        None => erro(StatusCode::INTERNAL_SERVER_ERROR, "a conversão falhou"),
    }
}

fn rotas(servico: Arc<Servico>) -> Router {
    Router::new()
        .route("/", post(receber))
        .route("/healthz", get(async || "ok"))
        .with_state(servico)
}

/// `lastro conversor`: `POST /` com o arquivo no corpo.
pub(crate) async fn servir() -> Result<(), Falha> {
    let mb: usize = match std::env::var("LIVRO_MAX_MB") {
        Ok(v) if !v.is_empty() => v
            .parse()
            .map_err(|_| "LIVRO_MAX_MB precisa ser um número")?,
        _ => 100,
    };
    let servico = Arc::new(Servico::novo(mb.saturating_mul(1024 * 1024)));
    let porta = tokio::net::TcpListener::bind("0.0.0.0:8081").await?;
    axum::serve(porta, rotas(servico)).await?;
    Ok(())
}
