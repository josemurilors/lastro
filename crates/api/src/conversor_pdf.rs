//! PDF com texto pelo `pdftohtml -xml` (Poppler), que entrega sumário, posição e tamanho da letra.

use std::{
    collections::HashMap,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

use quick_xml::events::Event;

use super::{
    Bruto, chave,
    epub::{atributo, leitor, texto_de},
    limpo,
};

const PAGINAS: usize = 3000;
const XML: u64 = 150 * 1024 * 1024;
/// Página com menos letras que isto conta como sem texto.
const POUCO: usize = 25;
/// Blocos do último recurso, sem sumário nem letra maior.
const BLOCO: u32 = 20;

#[derive(Default)]
struct Linha {
    topo: f32,
    esquerda: f32,
    largura: f32,
    altura: f32,
    tamanho: f32,
    texto: String,
}

struct Pagina {
    numero: u32,
    altura: f32,
    linhas: Vec<Linha>,
}

struct Documento {
    paginas: Vec<Pagina>,
    /// (profundidade, título, página)
    sumario: Vec<(usize, String, u32)>,
}

fn interpretar(xml: &str) -> Result<Documento, String> {
    let mut r = leitor(xml);
    let mut d = Documento {
        paginas: Vec::new(),
        sumario: Vec::new(),
    };
    let mut fontes: HashMap<String, f32> = HashMap::new();
    let mut atual: Option<Linha> = None;
    let mut item: Option<(u32, String)> = None;
    let mut fundo = 0usize;
    loop {
        let evento = r.read_event().map_err(|_| "o PDF está corrompido")?;
        match &evento {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let numero = |n| {
                    atributo(e, n)
                        .and_then(|v| v.parse::<f32>().ok())
                        .unwrap_or(0.0)
                };
                match e.local_name().as_ref() {
                    "fontspec" => {
                        fontes.insert(atributo(e, "id").unwrap_or_default(), numero("size"));
                    }
                    "page" => d.paginas.push(Pagina {
                        numero: numero("number") as u32,
                        altura: numero("height"),
                        linhas: Vec::new(),
                    }),
                    "text" => {
                        let fonte = atributo(e, "font").unwrap_or_default();
                        atual = Some(Linha {
                            topo: numero("top"),
                            esquerda: numero("left"),
                            largura: numero("width"),
                            altura: numero("height"),
                            tamanho: fontes.get(&fonte).copied().unwrap_or(0.0),
                            texto: String::new(),
                        });
                    }
                    "outline" => fundo += 1,
                    "item" => item = Some((numero("page") as u32, String::new())),
                    _ => {}
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "text" => {
                    if let (Some(l), Some(p)) = (atual.take(), d.paginas.last_mut()) {
                        juntar_na_linha(&mut p.linhas, l);
                    }
                }
                "outline" => fundo = fundo.saturating_sub(1),
                "item" => {
                    if let Some((pagina, titulo)) = item.take() {
                        d.sumario.push((fundo, titulo, pagina));
                    }
                }
                _ => {}
            },
            _ => {
                if let Some(t) = texto_de(&evento) {
                    if let Some(l) = &mut atual {
                        l.texto.extend(limpo(&t));
                    } else if let Some((_, titulo)) = &mut item {
                        titulo.push_str(&t);
                    }
                }
            }
        }
    }
    Ok(d)
}

/// O Poppler parte a linha quando a fonte muda: pedaços vizinhos voltam a ser uma.
fn juntar_na_linha(linhas: &mut Vec<Linha>, l: Linha) {
    if l.texto.trim().is_empty() {
        return;
    }
    if let Some(a) = linhas.last_mut() {
        let vao = l.esquerda - (a.esquerda + a.largura);
        // Vão grande é outra coluna.
        if (l.topo - a.topo).abs() < a.altura / 2.0
            && l.esquerda > a.esquerda
            && vao < a.tamanho * 2.0
        {
            if vao > a.tamanho * 0.2 && !a.texto.ends_with(' ') {
                a.texto.push(' ');
            }
            a.texto.push_str(&l.texto);
            a.largura = l.esquerda + l.largura - a.esquerda;
            a.tamanho = a.tamanho.max(l.tamanho);
            return;
        }
    }
    linhas.push(l);
}

fn na_margem(l: &Linha, altura: f32) -> bool {
    l.topo < altura * 0.1 || l.topo + l.altura > altura * 0.9
}

fn sem_numeros(texto: &str) -> String {
    let mut saida = String::new();
    for c in texto.trim().to_lowercase().chars() {
        match c {
            c if c.is_ascii_digit() => {
                if !saida.ends_with('#') {
                    saida.push('#');
                }
            }
            c => saida.push(c),
        }
    }
    saida
}

fn numero_de_pagina(texto: &str) -> bool {
    let t = texto.trim().to_lowercase();
    let t = t.trim_matches(['-', '–', '—', ' ']);
    !t.is_empty()
        && t.len() <= 8
        && (t.bytes().all(|b| b.is_ascii_digit()) || t.bytes().all(|b| b"ivxlc".contains(&b)))
}

/// Tira cabeçalho, rodapé e número de página: o que se repete nas margens.
fn tirar_repetidos(paginas: &mut [Pagina]) {
    let mut vezes: HashMap<String, usize> = HashMap::new();
    for p in paginas.iter() {
        for l in p.linhas.iter().filter(|l| na_margem(l, p.altura)) {
            *vezes.entry(sem_numeros(&l.texto)).or_default() += 1;
        }
    }
    for p in paginas {
        let altura = p.altura;
        p.linhas.retain(|l| {
            !na_margem(l, altura)
                || !(numero_de_pagina(&l.texto) || vezes[&sem_numeros(&l.texto)] >= 3)
        });
    }
}

/// Junta `linha` ao parágrafo aberto, desfazendo a hifenização de fim de linha.
fn emendar(saida: &mut String, linha: &str) {
    let mut letras = saida.chars().rev();
    let partida = letras.next() == Some('-') && letras.next().is_some_and(char::is_alphabetic);
    if partida && linha.chars().next().is_some_and(char::is_lowercase) {
        // shortcut: composta partida no fim da linha perde o hífen ("guarda-chuva"); só a
        // ênclise é reconhecida. Um dicionário resolveria.
        let palavra = linha.split(|c: char| !c.is_alphabetic()).next();
        if !matches!(
            palavra.unwrap_or_default(),
            "se" | "lo" | "la" | "los" | "las" | "me" | "te" | "lhe" | "lhes" | "nos" | "vos"
        ) {
            saida.pop();
        }
    } else {
        saida.push(' ');
    }
    saida.push_str(linha);
}

/// Começo de parágrafo ou título: (posição, página, chave do texto, tamanho se for título).
struct Marco {
    de: usize,
    pagina: u32,
    chave: String,
    titulo: Option<(u32, String)>,
}

fn escrever(paginas: &[Pagina], corpo: f32, b: &mut Bruto) -> (Vec<Marco>, HashMap<u32, usize>) {
    // Tamanhos de título, do maior para o menor.
    let e_titulo = |l: &Linha| {
        l.tamanho > corpo * 1.15
            && l.texto.chars().count() < 120
            && l.texto.chars().any(char::is_alphabetic)
    };
    let mut tamanhos: Vec<u32> = paginas
        .iter()
        .flat_map(|p| p.linhas.iter().filter(|l| e_titulo(l)))
        .map(|l| l.tamanho.round() as u32)
        .collect();
    tamanhos.sort_unstable_by(|a, b| b.cmp(a));
    tamanhos.dedup();

    let mut marcos: Vec<Marco> = Vec::new();
    let mut inicios = HashMap::new();
    let mut antes: Option<(&Linha, u32)> = None;
    for p in paginas {
        inicios.insert(p.numero, b.texto.len());
        let mut marca = Some(format!("\u{2}{}\u{3}", p.numero));
        for l in &p.linhas {
            let texto = l.texto.split_whitespace().collect::<Vec<_>>().join(" ");
            let titulo = e_titulo(l);
            let novo = match antes {
                None => true,
                Some((a, _)) if titulo || e_titulo(a) => {
                    // Título em duas linhas continua sendo um.
                    !(titulo
                        && e_titulo(a)
                        && a.tamanho == l.tamanho
                        && (l.topo - a.topo).abs() < a.altura * 1.8)
                }
                Some((a, pagina)) => {
                    let fim = a.texto.trim_end().ends_with(['.', '!', '?', ':', '"', '”']);
                    if pagina != p.numero || l.topo < a.topo {
                        fim
                    } else {
                        l.topo - a.topo > a.altura * 1.8 || l.esquerda - a.esquerda > l.tamanho
                    }
                }
            };
            antes = Some((l, p.numero));
            if !novo {
                // A marca vai depois da emenda, para não separar a palavra partida.
                emendar(&mut b.texto, &texto);
                b.texto.extend(marca.take());
                if titulo
                    && let Some(m) = marcos.last_mut()
                    && let Some((_, t)) = &mut m.titulo
                {
                    *t = format!("{t} {texto}");
                    m.chave = chave(t);
                }
                continue;
            }
            if !b.texto.is_empty() {
                b.texto.push_str("\n\n");
            }
            let de = b.texto.len();
            let tamanho = l.tamanho.round() as u32;
            if titulo {
                let n = tamanhos
                    .iter()
                    .position(|&t| t == tamanho)
                    .unwrap_or(0)
                    .min(2)
                    + 1;
                b.texto.push_str(&"#".repeat(n));
                b.texto.push(' ');
            }
            b.texto.extend(marca.take());
            if !titulo && texto.starts_with(['#', '\x60', '~']) {
                b.texto.push('\\');
            }
            b.texto.push_str(&texto);
            marcos.push(Marco {
                de,
                pagina: p.numero,
                chave: chave(&texto),
                titulo: titulo.then(|| (tamanho, texto.clone())),
            });
        }
    }
    (marcos, inicios)
}

/// `[1, 2, 3, 7]` vira "1 a 3, 7".
fn faixas(paginas: &[u32]) -> String {
    paginas
        .chunk_by(|a, b| a + 1 == *b)
        .map(|f| match f {
            [um] => um.to_string(),
            f => format!("{} a {}", f[0], f[f.len() - 1]),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Título e autor gravados no PDF, se houver.
fn ficha(caminho: &Path, b: &mut Bruto) {
    let Ok(saida) = Command::new("pdfinfo")
        .args(["-enc", "UTF-8"])
        .arg(caminho)
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };
    let texto = String::from_utf8_lossy(&saida.stdout);
    let campo = |nome: &str| {
        let linha = texto.lines().find_map(|l| l.strip_prefix(nome));
        linha.unwrap_or_default().trim().to_string()
    };
    (b.titulo, b.autor) = (campo("Title:"), campo("Author:"));
}

fn montar(mut d: Documento) -> Result<Bruto, String> {
    if d.paginas.len() > PAGINAS {
        return Err("o PDF passa de 3.000 páginas".into());
    }
    let letras: Vec<usize> = d
        .paginas
        .iter()
        .map(|p| {
            p.linhas
                .iter()
                .flat_map(|l| l.texto.chars())
                .filter(|c| !c.is_whitespace())
                .count()
        })
        .collect();
    if letras.iter().all(|&n| n < POUCO) {
        return Err(
            "este PDF não tem texto (parece escaneado); a leitura por OCR ainda não existe".into(),
        );
    }
    let mut b = Bruto::default();
    let sem_texto: Vec<u32> = d
        .paginas
        .iter()
        .zip(&letras)
        .filter(|(_, n)| **n < POUCO)
        .map(|(p, _)| p.numero)
        .collect();
    if !sem_texto.is_empty() {
        b.avisar(&format!(
            "páginas quase sem texto (o que for imagem ficou de fora, ainda sem OCR): {}",
            faixas(&sem_texto)
        ));
    }
    tirar_repetidos(&mut d.paginas);

    let mut pesos: HashMap<u32, usize> = HashMap::new();
    for l in d.paginas.iter().flat_map(|p| &p.linhas) {
        *pesos.entry(l.tamanho.round() as u32).or_default() += l.texto.len();
    }
    let corpo = pesos
        .into_iter()
        .max_by_key(|&(t, n)| (n, t))
        .map_or(0, |p| p.0);
    let (marcos, inicios) = escrever(&d.paginas, corpo as f32, &mut b);

    if let Some(topo) = d.sumario.iter().map(|s| s.0).min() {
        let unico = d.sumario.iter().filter(|s| s.0 == topo).count() == 1;
        let fundo = topo + usize::from(unico);
        for (_, titulo, pagina) in d.sumario.iter().filter(|s| s.0 <= fundo) {
            let Some(&inicio) = inicios.get(pagina) else {
                continue;
            };
            let k = chave(titulo);
            // Na página, o parágrafo que é o título; sem ele, o começo da página.
            let de = marcos
                .iter()
                .filter(|m| m.pagina == *pagina && !m.chave.is_empty())
                .find(|m| {
                    m.chave.starts_with(&k) || (m.titulo.is_some() && k.starts_with(&m.chave))
                })
                .map_or(inicio, |m| m.de);
            b.cortes.push((de, titulo.clone()));
        }
    }
    if !b.cortes.is_empty() {
        return Ok(b);
    }
    let mut vezes: HashMap<u32, usize> = HashMap::new();
    for m in &marcos {
        if let Some((t, _)) = &m.titulo {
            *vezes.entry(*t).or_default() += 1;
        }
    }
    if let Some(maior) = vezes.into_iter().filter(|v| v.1 >= 2).map(|v| v.0).max() {
        b.avisar("sem sumário: os capítulos foram deduzidos pelo tamanho da letra");
        b.cortes = marcos
            .iter()
            .filter_map(|m| match &m.titulo {
                Some((t, texto)) if *t >= maior => Some((m.de, texto.clone())),
                _ => None,
            })
            .collect();
    } else {
        b.avisar("sem sumário nem títulos: os capítulos são blocos de páginas");
        let ultima = d.paginas.last().map_or(1, |p| p.numero);
        for a in (1..=ultima).step_by(BLOCO as usize) {
            if let Some(&de) = inicios.get(&a) {
                let fim = (a + BLOCO - 1).min(ultima);
                b.cortes.push((de, format!("Páginas {a} a {fim}")));
            }
        }
    }
    Ok(b)
}

/// Roda dentro do processo com prazo e memória de `conversor::limitado`.
pub(super) fn ler(caminho: &Path) -> Result<Bruto, String> {
    const CORROMPIDO: &str = "o PDF está corrompido";
    let mut filho = Command::new("pdftohtml")
        .args(["-xml", "-i", "-stdout", "-enc", "UTF-8", "-l"])
        .arg((PAGINAS + 1).to_string())
        .arg(caminho)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "o conversor não tem o pdftohtml")?;
    let mut erros = filho.stderr.take().expect("pedido acima");
    // Em paralelo: um PDF ruim enche o stderr e travaria a escrita do XML.
    let erros = std::thread::spawn(move || {
        let mut comeco = Vec::new();
        let _ = (&mut erros).take(64 * 1024).read_to_end(&mut comeco);
        let _ = std::io::copy(&mut erros, &mut std::io::sink());
        String::from_utf8_lossy(&comeco).into_owned()
    });
    let mut xml = Vec::new();
    let lido = filho
        .stdout
        .take()
        .expect("pedido acima")
        .take(XML + 1)
        .read_to_end(&mut xml);
    if lido.is_err() || xml.len() as u64 > XML {
        let _ = filho.kill();
        let _ = filho.wait();
        return Err("o texto do PDF passa do limite".into());
    }
    let status = filho.wait().map_err(|_| CORROMPIDO)?;
    let erros = erros.join().unwrap_or_default();
    if !status.success() {
        // Morto por sinal: estourou o teto de memória (`bad_alloc` aborta).
        if status.code().is_none() {
            return Err("a conversão passou do tempo ou da memória permitidos".into());
        }
        // Senha para abrir, ou o PDF proíbe copiar o texto.
        return Err(
            if erros.contains("password") || erros.contains("Copying of text") {
                "o arquivo tem senha ou DRM; o Lastro não remove proteção".into()
            } else {
                CORROMPIDO.into()
            },
        );
    }
    let mut b = de_xml(&String::from_utf8_lossy(&xml))?;
    ficha(caminho, &mut b);
    Ok(b)
}

pub(super) fn de_xml(xml: &str) -> Result<Bruto, String> {
    montar(interpretar(xml)?)
}
