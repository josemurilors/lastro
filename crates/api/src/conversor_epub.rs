//! EPUB lido do ZIP em memória: nada é extraído para o disco, e o XML não resolve entidade
//! nem endereço externo (`quick-xml` não lê DTD).

use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use zip::ZipArchive;

use super::{Bruto, limpo};

const ITENS: usize = 5000;
const ABERTO: u64 = 300 * 1024 * 1024;
const ARQUIVO: u64 = 20 * 1024 * 1024;
const GRANDE: &str = "o EPUB aberto passa do limite (300 MB, 5.000 itens)";
const INVALIDO: &str = "este arquivo ZIP não é um EPUB válido";
const PROTEGIDO: &str = "o arquivo tem senha ou DRM; o Lastro não remove proteção";

struct Zip {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    resta: u64,
}

/// Conta os cabeçalhos do diretório central antes de o `zip` o carregar: cada entrada que
/// ele pode ler tem a sua assinatura, diga o que disser o fim do arquivo (inclusive ZIP64).
fn muitos_itens(bytes: &[u8]) -> bool {
    bytes
        .windows(4)
        .filter(|j| j == b"PK\x01\x02")
        .nth(ITENS)
        .is_some()
}

impl Zip {
    fn abrir(bytes: Vec<u8>) -> Result<Self, String> {
        if muitos_itens(&bytes) {
            return Err(GRANDE.into());
        }
        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALIDO)?;
        if zip.len() > ITENS {
            return Err(GRANDE.into());
        }
        let mut soma = 0u64;
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(|_| INVALIDO)?;
            if f.encrypted() {
                return Err(PROTEGIDO.into());
            }
            let nome = f.name().map_err(|_| INVALIDO)?;
            if nome.starts_with('/') || nome.contains('\\') || nome.split('/').any(|p| p == "..") {
                return Err("o EPUB tem caminho de arquivo inválido".into());
            }
            soma = soma.saturating_add(f.size());
        }
        if soma > ABERTO {
            return Err(GRANDE.into());
        }
        Ok(Self { zip, resta: ABERTO })
    }

    /// O tamanho declarado pode mentir: a leitura conta o que sai.
    fn ler(&mut self, nome: &str) -> Result<Option<String>, String> {
        let Ok(f) = self.zip.by_name(nome) else {
            return Ok(None);
        };
        let limite = self.resta.min(ARQUIVO);
        let mut bytes = Vec::new();
        f.take(limite + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "o EPUB está corrompido")?;
        if bytes.len() as u64 > limite {
            return Err(GRANDE.into());
        }
        self.resta -= bytes.len() as u64;
        // shortcut: só UTF-8; EPUB em UTF-16 sai ilegível.
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }
}

pub(super) fn leitor(xml: &str) -> Reader<&[u8]> {
    let mut r = Reader::from_str(xml);
    let c = r.config_mut();
    c.check_end_names = false;
    c.allow_unmatched_ends = true;
    c.allow_dangling_amp = true;
    r
}

pub(super) fn atributo(e: &BytesStart, nome: &str) -> Option<String> {
    let a = e
        .attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == nome)?;
    Some(
        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_or_else(|_| a.value.clone().into_owned(), |v| v.into_owned()),
    )
}

/// Texto de um evento; referência que não é caractere nem das conhecidas some.
pub(super) fn texto_de(evento: &Event) -> Option<String> {
    match evento {
        Event::Text(t) => Some(t.to_string()),
        Event::CData(t) => Some(t.to_string()),
        Event::GeneralRef(r) => {
            if let Ok(Some(c)) = r.resolve_char_ref() {
                return Some(c.into());
            }
            let c = match &**r {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => " ",
                "mdash" => "—",
                "ndash" => "–",
                "hellip" => "…",
                "lsquo" => "‘",
                "rsquo" => "’",
                "ldquo" => "“",
                "rdquo" => "”",
                _ => return None,
            };
            Some(c.into())
        }
        _ => None,
    }
}

fn percentual(s: &str) -> String {
    let b = s.as_bytes();
    let (mut saida, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        saida.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&saida).into_owned()
}

/// `href` relativo ao arquivo `base` vira (nome no ZIP, fragmento). Sair da raiz é recusa.
fn resolver(base: &str, href: &str) -> Result<(String, String), String> {
    let (caminho, fragmento) = href.split_once('#').unwrap_or((href, ""));
    let caminho = percentual(caminho);
    if caminho.is_empty() {
        return Ok((base.into(), fragmento.into()));
    }
    let mut partes: Vec<&str> = base.split('/').collect();
    partes.pop();
    for p in caminho.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                partes.pop().ok_or("o EPUB aponta para fora dele mesmo")?;
            }
            p => partes.push(p),
        }
    }
    Ok((partes.join("/"), fragmento.into()))
}

struct Item {
    caminho: String,
    tipo: String,
    propriedades: String,
}

/// (profundidade, título, href)
type Sumario = Vec<(usize, String, String)>;

/// `nav` do EPUB 3 ou `ncx` do EPUB 2.
fn sumario(xml: &str, ncx: bool) -> Sumario {
    let mut r = leitor(xml);
    let mut saida = Sumario::new();
    let (mut dentro, mut fundo, mut no_titulo) = (ncx, 0usize, false);
    let mut titulo = String::new();
    let mut href = String::new();
    while let Ok(evento) = r.read_event() {
        match &evento {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let nome = e.local_name();
                let abre = matches!(evento, Event::Start(_));
                match nome.as_ref() {
                    "nav" if !ncx => {
                        dentro = atributo(e, "type").is_some_and(|t| t.contains("toc"))
                    }
                    "ol" if !ncx && abre => fundo += 1,
                    "navPoint" if ncx && abre => fundo += 1,
                    "a" if !ncx && dentro && abre => {
                        href = atributo(e, "href").unwrap_or_default();
                        titulo.clear();
                        no_titulo = true;
                    }
                    "text" if ncx && abre => {
                        titulo.clear();
                        no_titulo = true;
                    }
                    "content" if ncx => {
                        if let Some(src) = atributo(e, "src") {
                            saida.push((fundo, std::mem::take(&mut titulo), src));
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "nav" if !ncx => dentro = false,
                "ol" if !ncx => fundo = fundo.saturating_sub(1),
                "navPoint" if ncx => fundo = fundo.saturating_sub(1),
                "a" if no_titulo && !ncx => {
                    no_titulo = false;
                    saida.push((
                        fundo,
                        std::mem::take(&mut titulo),
                        std::mem::take(&mut href),
                    ));
                }
                "text" if ncx => no_titulo = false,
                _ => {}
            },
            _ => {
                if no_titulo && let Some(t) = texto_de(&evento) {
                    titulo.push_str(&t);
                }
            }
        }
    }
    saida
}

/// Só acrescenta: os `id` já anotados são posições neste texto e não podem passar do fim.
fn bloco(saida: &mut String, quebras: usize) {
    let tem = saida.len() - saida.trim_end_matches('\n').len();
    if !saida.is_empty() {
        (tem..quebras).for_each(|_| saida.push('\n'));
    }
}

/// Texto corrido: espaços juntos e nada que vire título ou cerca no começo da linha.
fn escrever(saida: &mut String, texto: &str) {
    for c in limpo(texto) {
        if c.is_whitespace() {
            if !saida.is_empty() && !saida.ends_with([' ', '\n']) {
                saida.push(' ');
            }
        } else {
            if matches!(c, '#' | '\x60' | '~') && (saida.is_empty() || saida.ends_with('\n')) {
                saida.push('\\');
            }
            saida.push(c);
        }
    }
}

/// XHTML para Markdown, no fim de `b.texto`. Devolve onde está cada `id`.
fn xhtml(xml: &str, b: &mut Bruto) -> HashMap<String, usize> {
    let mut r = leitor(xml);
    let mut ids = HashMap::new();
    let (mut pular, mut pre) = (0usize, false);
    loop {
        let evento = match r.read_event() {
            Ok(e) => e,
            Err(_) => {
                b.avisar("há um arquivo do livro mal formado; pode faltar texto");
                break;
            }
        };
        match &evento {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let abre = matches!(evento, Event::Start(_));
                let nome = e.local_name();
                let nome = nome.as_ref();
                if matches!(nome, "img" | "svg" | "image") {
                    b.avisar_aqui("imagens ficaram de fora");
                }
                if matches!(nome, "head" | "script" | "style" | "svg" | "nav") || pular > 0 {
                    pular += usize::from(abre);
                    continue;
                }
                if atributo(e, "type").is_some_and(|t| t.contains("footnote")) {
                    b.avisar_aqui("notas de rodapé perderam a forma");
                }
                if let Some(id) = atributo(e, "id") {
                    ids.insert(id, b.texto.len());
                }
                match nome {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        bloco(&mut b.texto, 2);
                        let n = usize::from(nome.as_bytes()[1] - b'0');
                        b.texto.push_str(&"#".repeat(n));
                        b.texto.push(' ');
                    }
                    "p" | "div" | "section" | "blockquote" | "ul" | "ol" | "figure" => {
                        bloco(&mut b.texto, 2)
                    }
                    "table" => {
                        b.avisar_aqui("tabelas perderam a forma");
                        bloco(&mut b.texto, 2);
                    }
                    "tr" => bloco(&mut b.texto, 1),
                    "td" | "th" => {
                        if !b.texto.ends_with('\n') {
                            b.texto.push_str(" | ");
                        }
                    }
                    "li" => {
                        bloco(&mut b.texto, 1);
                        b.texto.push_str("- ");
                    }
                    "br" => bloco(&mut b.texto, 1),
                    "pre" if abre => {
                        bloco(&mut b.texto, 2);
                        b.texto.push_str("~~~~\n");
                        pre = true;
                    }
                    _ => {}
                }
            }
            Event::End(e) => {
                if pular > 0 {
                    pular -= 1;
                    continue;
                }
                match e.local_name().as_ref() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section"
                    | "blockquote" | "ul" | "ol" | "table" | "figure" => bloco(&mut b.texto, 2),
                    "pre" if pre => {
                        bloco(&mut b.texto, 1);
                        b.texto.push_str("~~~~");
                        bloco(&mut b.texto, 2);
                        pre = false;
                    }
                    _ => {}
                }
            }
            _ => {
                if pular == 0
                    && let Some(t) = texto_de(&evento)
                {
                    if pre {
                        b.texto.extend(limpo(&t));
                    } else {
                        escrever(&mut b.texto, &t);
                    }
                }
            }
        }
        if b.texto.len() > super::MARKDOWN {
            break;
        }
    }
    bloco(&mut b.texto, 2);
    ids
}

/// Fonte embaralhada não é DRM; qualquer outra cifra é.
fn protegido(cifras: &str) -> Result<(), String> {
    let mut r = leitor(cifras);
    while let Ok(evento) = r.read_event() {
        match &evento {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "EncryptionMethod" => {
                let algoritmo = atributo(e, "Algorithm").unwrap_or_default();
                if !matches!(
                    algoritmo.as_str(),
                    "http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC"
                ) {
                    return Err(PROTEGIDO.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn ler(bytes: Vec<u8>) -> Result<Bruto, String> {
    let mut zip = Zip::abrir(bytes)?;
    if zip
        .ler("mimetype")?
        .map(|m| m.trim().to_string())
        .as_deref()
        != Some("application/epub+zip")
    {
        return Err(INVALIDO.into());
    }
    if zip.ler("META-INF/rights.xml")?.is_some() {
        return Err(PROTEGIDO.into());
    }
    if let Some(cifras) = zip.ler("META-INF/encryption.xml")? {
        protegido(&cifras)?;
    }
    let container = zip.ler("META-INF/container.xml")?.ok_or(INVALIDO)?;
    let mut r = leitor(&container);
    let raiz = loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == "rootfile" => {
                break atributo(&e, "full-path").ok_or(INVALIDO)?;
            }
            Ok(Event::Eof) | Err(_) => return Err(INVALIDO.into()),
            _ => {}
        }
    };
    let opf = zip.ler(&raiz)?.ok_or(INVALIDO)?;
    let mut itens = HashMap::new();
    let (mut espinha, mut id_ncx) = (Vec::new(), None);
    let mut r = leitor(&opf);
    let (mut nome_do_livro, mut autor) = (String::new(), String::new());
    // 1: dentro de `title`; 2: dentro de `creator`. Só o primeiro de cada vale.
    let mut campo = 0;
    while let Ok(evento) = r.read_event() {
        match &evento {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "item" => {
                    let (Some(id), Some(href)) = (atributo(e, "id"), atributo(e, "href")) else {
                        continue;
                    };
                    let item = Item {
                        caminho: resolver(&raiz, &href)?.0,
                        tipo: atributo(e, "media-type").unwrap_or_default(),
                        propriedades: atributo(e, "properties").unwrap_or_default(),
                    };
                    itens.insert(id, item);
                }
                "spine" => id_ncx = atributo(e, "toc"),
                "itemref" => espinha.extend(atributo(e, "idref")),
                "title" if nome_do_livro.is_empty() => campo = 1,
                "creator" if autor.is_empty() => campo = 2,
                _ => {}
            },
            Event::End(_) => campo = 0,
            _ => {
                if let Some(t) = texto_de(&evento) {
                    match campo {
                        1 => nome_do_livro.push_str(&t),
                        2 => autor.push_str(&t),
                        _ => {}
                    }
                }
            }
        }
        if espinha.len() > ITENS {
            return Err(GRANDE.into());
        }
    }

    let mut b = Bruto {
        titulo: nome_do_livro,
        autor,
        ..Bruto::default()
    };
    let mut inicios = HashMap::new();
    let mut docs = Vec::new();
    for id in &espinha {
        let Some(item) = itens.get(id).filter(|i| i.tipo.contains("html")) else {
            continue;
        };
        // Arquivo repetido na espinha entra uma vez.
        if inicios.contains_key(&item.caminho) {
            continue;
        }
        let Some(xml) = zip.ler(&item.caminho)? else {
            b.avisar("falta um arquivo do livro; pode faltar texto");
            continue;
        };
        let de = b.texto.len();
        let ids = xhtml(&xml, &mut b);
        if b.texto.len() > super::MARKDOWN {
            return Err("o texto passa de 20 MB".into());
        }
        inicios.insert(item.caminho.clone(), (de, ids));
        docs.push(de);
    }

    let nav = itens
        .values()
        .find(|i| i.propriedades.split(' ').any(|p| p == "nav"))
        .map(|i| (i.caminho.clone(), false));
    let ncx = id_ncx
        .and_then(|id| itens.get(&id))
        .map(|i| (i.caminho.clone(), true));
    for (caminho, e_ncx) in [nav, ncx].into_iter().flatten() {
        let Some(xml) = zip.ler(&caminho)? else {
            continue;
        };
        let entradas = sumario(&xml, e_ncx);
        let Some(topo) = entradas.iter().map(|e| e.0).min() else {
            continue;
        };
        // Um só item no topo (o nome do livro): os capítulos são os de baixo.
        let fundo = topo + usize::from(entradas.iter().filter(|e| e.0 == topo).count() == 1);
        for (_, titulo, href) in entradas.into_iter().filter(|e| e.0 <= fundo) {
            let (arquivo, fragmento) = resolver(&caminho, &href)?;
            if let Some((de, ids)) = inicios.get(&arquivo) {
                let de = ids.get(&fragmento).copied().unwrap_or(*de);
                b.cortes.push((de, titulo));
            }
        }
        if !b.cortes.is_empty() {
            break;
        }
    }
    if b.cortes.is_empty() {
        b.avisar("sem sumário: os capítulos seguem a ordem dos arquivos");
        for (i, &de) in docs.iter().enumerate() {
            let ate = docs.get(i + 1).copied().unwrap_or(b.texto.len());
            let titulo = lastro_core::secoes::cortar(&b.texto[de..ate])
                .iter()
                .find(|s| !s.titulo.is_empty())
                .map_or_else(|| format!("Parte {}", i + 1), |s| s.titulo.to_string());
            b.cortes.push((de, titulo));
        }
    }
    Ok(b)
}
