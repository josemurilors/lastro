//! Os arquivos de teste são montados aqui; o `pdftohtml` de verdade roda em testes/conversor.sh.

use std::io::{Cursor, Write};

use axum::body::Body;
use pulldown_cmark::{Event, Parser, Tag};
use tower::ServiceExt;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

fn titulos(l: &Livro) -> Vec<&str> {
    l.capitulos.iter().map(|c| c.titulo.as_str()).collect()
}

#[test]
fn markdown_divide_nos_titulos_e_rebaixa_os_internos() {
    let l = montar(markdown(
        "prefácio\n# Um\ntexto ![f](a.png) um.\n#### Dentro\nx\n```\n# código\n```\n# Dois\nfim",
    ))
    .unwrap();
    assert_eq!(titulos(&l), ["Início", "Um", "Dois"]);
    let um = &l.capitulos[1];
    assert!(
        um.texto.starts_with("texto  um.\n## Dentro"),
        "{}",
        um.texto
    );
    assert!(um.texto.contains("\n# código\n"));
    assert_eq!(um.descricao, "Dentro");
    assert_eq!(l.capitulos[2].descricao, "fim");
    assert_eq!(l.avisos, ["imagens ficaram de fora"]);
    assert_eq!(um.avisos, l.avisos);
    assert!(l.capitulos[2].avisos.is_empty());

    // Um só de nível 1: valem os de nível 2.
    let l = montar(markdown("# Livro\n## A\na\n## B\nb")).unwrap();
    assert_eq!(titulos(&l), ["A", "B"]);
    let l = montar(markdown("só um parágrafo. Outro.")).unwrap();
    assert_eq!(
        (titulos(&l), l.capitulos[0].descricao.as_str()),
        (vec!["Texto"], "só um parágrafo.")
    );
}

#[test]
fn secao_longa_ganha_titulo_e_capitulo_grande_se_divide() {
    let paragrafo = format!("{}\n\n", "palavra ".repeat(120));
    let texto = format!("# Grande\n## S\n{}# Outro\nx", paragrafo.repeat(600));
    let l = montar(markdown(&texto)).unwrap();
    assert_eq!(
        titulos(&l),
        ["Grande", "Grande (parte 2)", "Grande (parte 3)", "Outro"]
    );
    for c in &l.capitulos {
        assert!(c.texto.len() <= CAPITULO, "{}", c.texto.len());
        assert!(c.descricao.len() <= 160);
        for s in secoes::cortar(&c.texto) {
            assert!(s.texto.len() <= SECAO + 40, "{}", s.texto.len());
        }
    }
    assert!(l.capitulos[0].texto.contains("\n### Parte 2\n"));
    let palavras: usize = l
        .capitulos
        .iter()
        .map(|c| c.texto.matches("palavra").count())
        .sum();
    assert_eq!(palavras, 120 * 600);
}

#[test]
fn texto_grande_demais_e_vazio_sao_recusados() {
    assert!(
        montar(markdown(&"a".repeat(MARKDOWN + 1)))
            .unwrap_err()
            .contains("20 MB")
    );
    assert!(montar(markdown("# A\n# B\n")).is_err());
    assert!(montar(markdown(&"# t\nx\n".repeat(CAPITULOS + 1))).is_err());
}

fn zipar(arquivos: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (nome, dados) in arquivos {
        z.start_file(*nome, o).unwrap();
        z.write_all(dados).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn epub(extras: &[(&str, &[u8])], nav: bool) -> Vec<u8> {
    let container =
        br#"<container><rootfiles><rootfile full-path="O/c.opf"/></rootfiles></container>"#;
    let prop = if nav { r#" properties="nav""# } else { "" };
    let opf = format!(
        r#"<package><manifest><item id="n" href="nav.xhtml" media-type="application/xhtml+xml"{prop}/>
        <item id="a" href="t/a%20b.xhtml" media-type="application/xhtml+xml"/>
        <item id="c" href="t/c.xhtml" media-type="application/xhtml+xml"/></manifest>
        <spine><itemref idref="a"/><itemref idref="c"/></spine></package>"#
    );
    let sumario = br#"<html><body><nav epub:type="toc"><ol>
        <li><a href="t/a%20b.xhtml">Primeiro</a></li><li><a href="t/a%20b.xhtml#dois">Segundo</a></li>
        <li><a href="t/c.xhtml">Terceiro</a></li></ol></nav></body></html>"#;
    let a = r##"<!DOCTYPE html [<!ENTITY x SYSTEM "file:///etc/passwd">]>
        <html><head><title>não</title><style>p{}</style></head><body><h1>Primeiro</h1>
        <p>Ol&#225; &amp; &x; <em>mundo</em>.</p><script>alert()</script><img src="http://x/y.png"/>
        <h2 id="dois">Segundo</h2><p># não é título</p><ul><li>item</li></ul></body></html>"##;
    let c = "<html><body><h3>Detalhe</h3><p>fim</p></body></html>";
    let mut arquivos: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container),
        ("O/c.opf", opf.as_bytes()),
        ("O/nav.xhtml", sumario),
        ("O/t/a b.xhtml", a.as_bytes()),
        ("O/t/c.xhtml", c.as_bytes()),
    ];
    arquivos.extend_from_slice(extras);
    zipar(&arquivos)
}

fn de_epub(bytes: Vec<u8>) -> Result<Livro, String> {
    montar(epub::ler(bytes)?)
}

#[test]
fn epub_segue_o_sumario_sem_resolver_entidade() {
    let l = de_epub(epub(&[], true)).unwrap();
    assert_eq!(titulos(&l), ["Primeiro", "Segundo", "Terceiro"]);
    assert_eq!(l.capitulos[0].texto, "Olá & mundo.");
    assert_eq!(l.capitulos[1].texto, "\\# não é título\n\n- item");
    assert_eq!(l.capitulos[2].texto, "## Detalhe\n\nfim");
    assert_eq!(l.avisos, ["imagens ficaram de fora"]);

    let l = de_epub(epub(&[], false)).unwrap();
    assert_eq!(titulos(&l), ["Primeiro", "Detalhe"]);
    assert!(l.avisos.iter().any(|a| a.starts_with("sem sumário")));
}

#[test]
fn epub_hostil_e_recusado() {
    let recusa = |bytes: Vec<u8>, trecho: &str| {
        let erro = de_epub(bytes).unwrap_err();
        assert!(erro.contains(trecho), "{trecho}: {erro}");
    };
    // 21 MB de zeros num arquivo do livro: poucos KB comprimidos.
    let bomba = vec![b' '; 21 * 1024 * 1024];
    let z = zipar(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", &bomba),
    ]);
    assert!(z.len() < 100_000);
    recusa(z, "limite");
    // Muitos que somam mais de 300 MB, sem nenhum ser lido.
    let nomes: Vec<String> = (0..16).map(|i| format!("{i}")).collect();
    let soma: Vec<(&str, &[u8])> = nomes
        .iter()
        .map(|n| (n.as_str(), bomba.as_slice()))
        .collect();
    recusa(zipar(&soma), "limite");
    recusa(epub(&[("../fora", b"x")], true), "caminho");
    recusa(epub(&[("META-INF/rights.xml", b"x")], true), "DRM");
    let cifra =
        br#"<e><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></e>"#;
    recusa(epub(&[("META-INF/encryption.xml", cifra)], true), "DRM");
    let fonte = br#"<e><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/></e>"#;
    de_epub(epub(&[("META-INF/encryption.xml", fonte)], true)).unwrap();
    // ZIP qualquer com nome `.epub`, e ZIP cortado.
    recusa(zipar(&[("a.txt", b"x")]), "não é um EPUB");
    recusa(b"PK\x03\x04lixo".to_vec(), "não é um EPUB");
    let para_fora =
        br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
    let opf = br#"<package><manifest><item id="a" href="../../x.xhtml" media-type="text/html"/></manifest></package>"#;
    recusa(
        zipar(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", para_fora),
            ("c.opf", opf),
        ]),
        "fora dele",
    );
}

#[test]
fn tipo_vem_do_conteudo() {
    let dir = std::env::temp_dir().join(format!("lastro-conv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tentar = |dados: &[u8]| {
        let p = dir.join("x.pdf");
        std::fs::write(&p, dados).unwrap();
        converter(&p)
    };
    for ruim in [
        b"<!DOCTYPE html><html>".as_slice(),
        b"\x7fELF\x02\x01\x01\0",
        b"\xff\xfe\xfd",
    ] {
        assert!(tentar(ruim).unwrap_err().contains("não reconhecido"));
    }
    assert!(tentar(b"").is_err());
    assert_eq!(titulos(&tentar(b"texto").unwrap()), ["Texto"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn prazo_e_memoria_encerram_o_processo() {
    let os = |s: &'static str| std::ffi::OsStr::new(s);
    let comeco = std::time::Instant::now();
    // Que o neto morre junto é testado em testes/conversor.sh: o `timeout` é o da imagem.
    assert!(limitado(&[os("sleep"), os("30")], 1).is_err());
    assert!(comeco.elapsed().as_secs() < 10);
    let gula = os("head -c 2000000000 /dev/zero | tail >/dev/null");
    assert!(limitado(&[os("sh"), os("-c"), gula], 20).is_err());
    assert_eq!(limitado(&[os("echo"), os("ok")], 5).unwrap(), b"ok\n");
}

/// XML como o do `pdftohtml`: (topo, tamanho, texto) por página.
fn xml(paginas: &[Vec<(u32, u32, String)>], sumario: &str) -> String {
    let mut s = String::from("<pdf2xml>");
    for (i, linhas) in paginas.iter().enumerate() {
        s += &format!(r#"<page number="{}" height="1000" width="800">"#, i + 1);
        if i == 0 {
            s += r#"<fontspec id="12" size="12"/><fontspec id="24" size="24"/>"#;
        }
        for (topo, tamanho, texto) in linhas {
            s += &format!(
                r#"<text top="{topo}" left="80" width="600" height="{}" font="{tamanho}">{texto}</text>"#,
                tamanho + 3
            );
        }
        s += "</page>";
    }
    s + sumario + "</pdf2xml>"
}

/// Quatro páginas com cabeçalho e número repetidos e um título nas páginas 1 e 3.
fn paginas() -> Vec<Vec<(u32, u32, String)>> {
    (1..=4)
        .map(|p| {
            let mut l = vec![(20, 12, "Meu Livro".into())];
            if p % 2 == 1 {
                l.push((150, 24, format!("Capítulo {}", p / 2 + 1)));
            }
            l.push((300, 12, "Uma frase com pala-".into()));
            l.push((318, 12, "vra partida que continua e guarda-".into()));
            l.push((336, 12, format!("se na página {p}.")));
            l.push((970, 12, format!("{p}")));
            l
        })
        .collect()
}

fn de_xml(xml: &str) -> Result<Livro, String> {
    montar(pdf::de_xml(xml)?)
}

#[test]
fn pdf_junta_linhas_e_tira_o_que_se_repete() {
    let l = de_xml(&xml(&paginas(), "")).unwrap();
    assert_eq!(titulos(&l), ["Capítulo 1", "Capítulo 2"]);
    assert!(l.avisos[0].contains("deduzidos"));
    let um = &l.capitulos[0].texto;
    assert_eq!(
        um,
        "Uma frase com palavra partida que continua e guarda-se na página 1.\n\n\
         Uma frase com palavra partida que continua e guarda-se na página 2."
    );
    assert!(!um.contains("Meu Livro"));
}

#[test]
fn pdf_usa_o_sumario_e_sem_nada_usa_blocos() {
    let sumario =
        r#"<outline><item page="1">Abertura</item><item page="3">Capítulo 2</item></outline>"#;
    let l = de_xml(&xml(&paginas(), sumario)).unwrap();
    assert_eq!(titulos(&l), ["Abertura", "Capítulo 2"]);
    assert!(l.avisos.is_empty());

    let lisas: Vec<_> = (1..=45)
        .map(|p| vec![(300, 12, format!("Página {p} {}.", "com texto ".repeat(200)))])
        .collect();
    let l = de_xml(&xml(&lisas, "")).unwrap();
    assert_eq!(
        titulos(&l),
        ["Páginas 1 a 20", "Páginas 21 a 40", "Páginas 41 a 45"]
    );
    // Mais de 8 KB sem título: o novo diz de que páginas é.
    let um = &l.capitulos[0].texto;
    assert!(um.contains("\n### Páginas "), "{um:.200}");
    assert!(!um.contains(['\u{2}', '\u{3}']));
}

#[test]
fn pdf_sem_texto_ou_longo_demais_e_recusado() {
    let vazio = vec![vec![(300, 12, "3".to_string())]; 5];
    assert!(de_xml(&xml(&vazio, "")).unwrap_err().contains("OCR"));
    assert!(de_xml("<pdf2xml></pdf2xml>").unwrap_err().contains("OCR"));
    let longo = vec![Vec::new(); 3001];
    assert!(de_xml(&xml(&longo, "")).unwrap_err().contains("3.000"));
}

/// Nada do que sai é imagem, HTML, ligação fora da web, `||…||` ou `{{secret:}}`.
fn inerte(texto: &str) {
    for evento in Parser::new(texto) {
        match evento {
            Event::Html(h) | Event::InlineHtml(h) => panic!("HTML {h:?} em {texto:?}"),
            Event::Start(Tag::Image { .. }) => panic!("imagem em {texto:?}"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                assert!(dest_url.starts_with("http"), "{dest_url} em {texto:?}")
            }
            Event::Text(t) => assert!(!t.contains("{{secret:"), "{texto:?}"),
            _ => {}
        }
    }
    assert!(!texto.contains("{{secret:"), "{texto:?}");
    assert_eq!(
        lastro_core::ocultos::achar(texto),
        Ok(Vec::new()),
        "{texto:?}"
    );
}

const HOSTIL: &str = "![a](anexo:0123456789abcdef0123456789abcdef) ![b][r] [c](#segredo:0a1b2c3d)\n\
[r]: anexo:0123456789abcdef0123456789abcdef\n<img src=x onerror=a> <https://x> \\<b>\n\
{{secret:0a1b2c3d}} {\\{secret\\:0a1b2c3d}} &#123;&#123;secret:0a1b2c3d}} \\{\\{secret:0a1b2c3d}}\n\
Senha ||abc|| e x|| solta |||\n<a href=\"`\">`<i>` fim [w](https://exemplo.org) AT&amp;T";

#[test]
fn texto_hostil_fica_inerte() {
    inerte(&neutralizar(HOSTIL));
    for t in [
        "<div>\n```\n<b>\n```\n</div>",
        "`<` e `a || b`",
        "~~~\n||x|| <b>\n~~~",
    ] {
        inerte(&neutralizar(t));
    }
    // Código e texto comum não mudam.
    let comum =
        "a < b é `x<y>`, AT & T, [w](https://exemplo.org)\n\n```\nif a || b { v[0](<c>) }\n```";
    assert_eq!(neutralizar(comum), comum.replacen("a < b", "a \\< b", 1));
    assert_eq!(neutralizar(&neutralizar(HOSTIL)), neutralizar(HOSTIL));
}

#[test]
fn nenhum_formato_deixa_passar_sintaxe_ativa() {
    let md = montar(markdown(&format!(
        "# {{{{secret:0a1b2c3d}}}} ||t||\n{HOSTIL}\n# B\nb"
    )))
    .unwrap();
    let xhtml = HOSTIL.replace('&', "&amp;").replace('<', "&lt;");
    let pagina = format!("<html><body><h1>Um</h1><p>{xhtml}</p><pre>{xhtml}</pre></body></html>");
    let e = de_epub(epub_de(&[("a", &pagina)], None)).unwrap();
    let linhas: Vec<_> = (0..)
        .step_by(30)
        .zip(xhtml.lines())
        .map(|(y, l)| (200 + y, 12, l.to_string()))
        .collect();
    let p = de_xml(&xml(&[linhas], "")).unwrap();
    for livro in [md, e, p] {
        for c in &livro.capitulos {
            inerte(&c.texto);
            for curto in [&c.titulo, &c.descricao] {
                assert!(
                    !curto.contains("||") && !curto.contains("{{secret:"),
                    "{curto}"
                );
            }
        }
    }
}

/// EPUB mínimo com os arquivos na espinha e, se houver, um sumário `ncx` (EPUB 2).
fn epub_de(docs: &[(&str, &str)], ncx: Option<&str>) -> Vec<u8> {
    let container =
        br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
    let mut itens = String::new();
    let mut espinha = String::new();
    for (id, _) in docs {
        itens +=
            &format!(r#"<item id="{id}" href="{id}.xhtml" media-type="application/xhtml+xml"/>"#);
        espinha += &format!(r#"<itemref idref="{id}"/>"#);
    }
    let opf = format!(
        r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>O Livro</dc:title>
        <dc:creator>Ana &amp; Bia</dc:creator></metadata><manifest>{itens}
        <item id="n" href="t.ncx" media-type="application/x-dtbncx+xml"/></manifest>
        <spine toc="n">{espinha}</spine></package>"#
    );
    let mut arquivos: Vec<(String, Vec<u8>)> = vec![
        ("mimetype".into(), b"application/epub+zip".to_vec()),
        ("META-INF/container.xml".into(), container.to_vec()),
        ("c.opf".into(), opf.into_bytes()),
    ];
    arquivos.extend(
        docs.iter()
            .map(|(id, x)| (format!("{id}.xhtml"), x.as_bytes().to_vec())),
    );
    if let Some(n) = ncx {
        arquivos.push(("t.ncx".into(), n.as_bytes().to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = arquivos
        .iter()
        .map(|a| (a.0.as_str(), a.1.as_slice()))
        .collect();
    zipar(&refs)
}

#[test]
fn epub_2_segue_o_ncx_e_junta_titulo_sem_texto() {
    let ponto = |t: &str, src: &str| {
        format!(
            r#"<navPoint><navLabel><text>{t}</text></navLabel><content src="{src}"/></navPoint>"#
        )
    };
    let ncx = format!(
        "<ncx><docTitle><text>O Livro</text></docTitle><navMap>{}{}{}{}</navMap></ncx>",
        ponto("Capa", "capa.xhtml"),
        ponto("Parte I", "p.xhtml"),
        ponto("Um", "u.xhtml"),
        ponto("Dois", "u.xhtml#d"),
    );
    let l = de_epub(epub_de(
        &[
            ("capa", "<html><body><img src='c.png'/></body></html>"),
            ("p", "<html><body><h1>Parte I</h1></body></html>"),
            (
                "u",
                "<html><body><p>um</p><h2 id='d'>Dois</h2><p>dois</p></body></html>",
            ),
        ],
        Some(&ncx),
    ))
    .unwrap();
    assert_eq!(titulos(&l), ["Parte I: Um", "Dois"]);
    assert_eq!(l.titulo.as_deref(), Some("O Livro"));
    assert_eq!(l.autor.as_deref(), Some("Ana & Bia"));
    assert!(
        l.avisos
            .iter()
            .any(|a| a == "sem texto, ficou de fora: Capa"),
        "{:?}",
        l.avisos
    );
    assert!(l.capitulos[0].avisos[0].contains("Parte I"));

    let l = montar(markdown("# Livro\n## Parte I\n## A\na")).unwrap();
    assert_eq!(
        (titulos(&l), l.titulo.as_deref()),
        (vec!["Parte I: A"], Some("Livro"))
    );
}

/// Um `id` dentro de `<pre>`, depois de espaços finais, apontava além do fim do texto.
#[test]
fn id_no_fim_de_um_pre_nao_estoura_o_texto() {
    let ncx = r#"<ncx><navMap><navPoint><navLabel><text>A</text></navLabel><content src="a.xhtml"/></navPoint>
        <navPoint><navLabel><text>Fim</text></navLabel><content src="a.xhtml#f"/></navPoint></navMap></ncx>"#;
    let a = format!(
        "<html><body><pre>x{}<span id='f'></span></pre></body></html>",
        " ".repeat(500)
    );
    let l = de_epub(epub_de(&[("a", &a)], Some(ncx))).unwrap();
    // O corte cai dentro do bloco de código; importa não entrar em pânico.
    assert_eq!(titulos(&l)[0], "A");
}

/// A emenda de palavra partida na virada de página tirava o hífen depois de anotar a posição.
#[test]
fn emenda_com_acento_na_virada_de_pagina_nao_estoura() {
    let paginas = vec![
        vec![(300, 12, "Uma frase longa o bastante com pala-".to_string())],
        vec![(
            300,
            12,
            "érea que continua na outra página do livro.".to_string(),
        )],
    ];
    let sumario = r#"<outline><item page="1">A</item><item page="2">B</item></outline>"#;
    let l = de_xml(&xml(&paginas, sumario)).unwrap();
    assert_eq!(titulos(&l), ["A", "B"]);
}

#[test]
fn pdf_misto_avisa_as_paginas_sem_texto() {
    let mut paginas = vec![vec![(300, 12, "texto ".repeat(40))]];
    paginas.extend(vec![Vec::new(); 9]);
    paginas.push(vec![(300, 12, "mais texto ".repeat(10))]);
    paginas.push(Vec::new());
    let l = de_xml(&xml(&paginas, "")).unwrap();
    assert!(l.avisos[0].ends_with(": 2 a 10, 12"), "{:?}", l.avisos);
}

#[test]
fn zip_com_entradas_demais_para_antes_do_diretorio() {
    let nomes: Vec<String> = (0..5001).map(|i| i.to_string()).collect();
    let arquivos: Vec<(&str, &[u8])> = nomes.iter().map(|n| (n.as_str(), b"".as_slice())).collect();
    let mut z = zipar(&arquivos);
    assert!(de_epub(z.clone()).unwrap_err().contains("limite"));
    // Fim do arquivo mentindo que são duas: a contagem é a dos cabeçalhos.
    let fim = z.len() - 22;
    z[fim + 8..fim + 12].copy_from_slice(&[2, 0, 2, 0]);
    assert!(de_epub(z).unwrap_err().contains("limite"));
}

fn servico(converter: fn(&Path) -> Result<Vec<u8>, String>) -> Arc<Servico> {
    Arc::new(Servico {
        converter,
        ..Servico::novo(1024)
    })
}

fn pedido(corpo: Body) -> axum::http::Request<Body> {
    axum::http::Request::post("/").body(corpo).unwrap()
}

fn parado() -> Body {
    Body::from_stream(futures_util::stream::pending::<
        Result<Vec<u8>, std::io::Error>,
    >())
}

async fn ate(condicao: impl Fn() -> bool) {
    for _ in 0..200 {
        if condicao() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("não aconteceu");
}

#[tokio::test]
async fn fila_cheia_recusa_e_envio_parado_vence() {
    let s = servico(|_| Ok(Vec::new()));
    let presos: Vec<_> = (0..FILA)
        .map(|_| tokio::spawn(rotas(s.clone()).oneshot(pedido(parado()))))
        .collect();
    ate(|| s.fila.available_permits() == 0).await;
    let r = rotas(s.clone()).oneshot(pedido(parado())).await.unwrap();
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
    presos.iter().for_each(|p| p.abort());
    ate(|| s.fila.available_permits() == FILA).await;

    let s = Arc::new(Servico {
        prazo_envio: Duration::from_millis(20),
        ..Servico::novo(1024)
    });
    let r = rotas(s.clone()).oneshot(pedido(parado())).await.unwrap();
    assert_eq!(r.status(), StatusCode::REQUEST_TIMEOUT);
    assert!(s.vez.try_lock().is_ok());
}

#[tokio::test]
async fn desistir_nao_abre_a_vaga_antes_do_fim_do_trabalho() {
    static ARQUIVO: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    let s = servico(|caminho| {
        *ARQUIVO.lock().unwrap() = Some(caminho.into());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(std::fs::read(caminho).unwrap(), b"abc");
        Ok(Vec::new())
    });
    let pedindo = tokio::spawn(rotas(s.clone()).oneshot(pedido(Body::from("abc"))));
    ate(|| ARQUIVO.lock().unwrap().is_some()).await;
    pedindo.abort();
    let _ = pedindo.await;
    assert!(s.vez.try_lock().is_err());
    assert_eq!(s.fila.available_permits(), FILA - 1);
    ate(|| s.vez.try_lock().is_ok() && s.fila.available_permits() == FILA).await;
    let caminho = ARQUIVO.lock().unwrap().clone().unwrap();
    assert!(!caminho.exists());
}
