//! `lastro pacote`: exporta e importa pastas de Markdown (docs/pacote.md). Grava pelas mesmas
//! funções da API, com a conta local como autora. Nenhuma mensagem repete conteúdo de arquivo:
//! só caminho e linha.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use lastro_core::{
    chaves, ocultos,
    pacote::{self as formato, Cabecalho},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;

use crate::{
    Falha, anexos, canais,
    documentos::{self, Texto, tem_senha},
    erro::Erro,
    estado::{Config, Estado},
    fila::{self, Mudanca},
    importacoes::barrado_no_livro,
    sessao::{self, Autenticado},
};

#[path = "pacote_tudo.rs"]
pub(crate) mod tudo;

const FORMATO: &str = "lastro-pacote/2";
const FORMATO_ANTIGO: &str = "lastro-pacote/1";
const TAMANHO: u64 = 256 * 1024;
const ARQUIVOS: usize = 1000;

#[derive(Serialize, Deserialize)]
struct Manifesto {
    formato: String,
    nome: String,
    grupo: String,
    canais: Vec<Pasta>,
    criado_em: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Pasta {
    pub(crate) pasta: String,
    pub(crate) nome: String,
}

impl From<Erro> for Falha {
    fn from(e: Erro) -> Self {
        match e {
            Erro::Invalido(m) => m.into(),
            Erro::NaoAutenticado => "não há conta local ativa".into(),
            Erro::PareceChave(_) => "há uma chave ou token num nome".into(),
            Erro::Interno(d) => format!("erro interno: {d}").into(),
            outro => format!("recusado: {outro:?}").into(),
        }
    }
}

pub async fn executar(cfg: Config, args: &[&str]) -> Result<(), Falha> {
    let estado = Estado::novo(cfg);
    match args {
        ["exportar", grupo, pasta] => exportar(&estado, grupo, Path::new(pasta), false).await,
        ["exportar", grupo, pasta, "--com-restritos"] => {
            exportar(&estado, grupo, Path::new(pasta), true).await
        }
        ["exportar-tudo", pasta] => tudo::exportar(&estado, Path::new(pasta)).await,
        ["importar-tudo", pasta, "--aplicar", "--quem-ve", quem] => {
            tudo::importar(&estado, Path::new(pasta), quem).await
        }
        ["importar", pasta, opcoes @ ..] => {
            let (mut aplicar, mut quem_ve, mut resto) = (false, None, opcoes);
            let (mut espaco, mut pular) = ("humano", false);
            loop {
                resto = match resto {
                    [] => break,
                    ["--aplicar", r @ ..] => {
                        aplicar = true;
                        r
                    }
                    ["--pular-barradas", r @ ..] => {
                        pular = true;
                        r
                    }
                    ["--espaco", e @ ("ia" | "humano"), r @ ..] => {
                        espaco = e;
                        r
                    }
                    ["--quem-ve", quem, r @ ..] => {
                        quem_ve = Some(*quem);
                        r
                    }
                    _ => return Err("opção desconhecida".into()),
                };
            }
            let pasta = Path::new(pasta);
            importar(&estado, pasta, aplicar, quem_ve, espaco, pular).await
        }
        _ => Err("uso: lastro pacote exportar <grupo> <pasta> | importar <pasta> | exportar-tudo <pasta> | importar-tudo <pasta>".into()),
    }
}

/// `{{secret:id}}` vira o aviso com o rótulo: o valor e a referência ficam aqui.
fn redigir(texto: &str, rotulos: &HashMap<String, String>) -> String {
    let mut saida = String::new();
    let mut resto = texto;
    while let Some((antes, depois)) = resto.split_once("{{secret:") {
        let Some((id, depois)) = depois.split_once("}}") else {
            break;
        };
        let rotulo = rotulos.get(id).map_or("desconhecido", String::as_str);
        let rotulo = rotulo.replace([']', '\r', '\n'], " ");
        saida = saida + antes + "[senha no cofre: " + &rotulo + "]";
        resto = depois;
    }
    saida + resto
}

async fn rotulos(estado: &Estado) -> Result<HashMap<String, String>, Falha> {
    let linhas: Vec<(String, String)> = sqlx::query_as("SELECT id, rotulo FROM segredos")
        .fetch_all(&estado.cfg.pool)
        .await?;
    Ok(linhas.into_iter().collect())
}

fn barrado_no_texto(texto: &str) -> Option<(usize, &'static str)> {
    let linha_de = |byte: usize| texto[..byte].matches('\n').count() + 1;
    if let Some(i) = texto.find("{{secret:") {
        return Some((linha_de(i), "referência a segredo do cofre"));
    }
    match ocultos::achar(texto) {
        Ok(achados) => {
            if let Some(o) = achados.first() {
                return Some((linha_de(o.inicio), "senha entre || ||"));
            }
        }
        Err(_) => {
            let n = texto
                .split('\n')
                .position(|l| ocultos::achar(l).is_err())
                .map_or(1, |i| i + 1);
            return Some((n, "|| sem par"));
        }
    }
    if let Some(&n) = formato::linhas_suspeitas(texto).first() {
        return Some((n, "linha com cara de senha em claro"));
    }
    if let Some(i) = chaves::achar(texto) {
        return Some((linha_de(i), "chave ou token de acesso"));
    }
    None
}

/// Por que o texto não pode atravessar, com a linha. O mesmo critério vale para sair e entrar.
pub(crate) async fn barrado(
    estado: &Estado,
    texto: &str,
) -> Result<Option<(usize, &'static str)>, Falha> {
    if let Some(achado) = barrado_no_texto(texto) {
        return Ok(Some(achado));
    }
    Ok(linha_da_senha(estado, texto)
        .await?
        .map(|n| (n, "senha cadastrada")))
}

/// Em que linha o texto passa a conter uma senha cadastrada.
pub(crate) async fn linha_da_senha(estado: &Estado, texto: &str) -> Result<Option<usize>, Falha> {
    if !tem_senha(estado, texto).await? {
        return Ok(None);
    }
    // A senha pode estar partida entre linhas: procura o menor começo do texto que já a contém.
    let fins: Vec<usize> = texto
        .match_indices('\n')
        .map(|(i, _)| i)
        .chain([texto.len()])
        .collect();
    let (mut a, mut b) = (0, fins.len() - 1);
    while a < b {
        let meio = (a + b) / 2;
        if tem_senha(estado, &texto[..fins[meio]]).await? {
            b = meio;
        } else {
            a = meio + 1;
        }
    }
    Ok(Some(a + 1))
}

struct Documento {
    id: i64,
    tipo: String,
    titulo: String,
    conteudo: String,
    numero: i32,
}

/// Exporta o conteúdo atual do grupo e os anexos pertencentes às páginas exportadas.
pub(crate) async fn exportar(
    estado: &Estado,
    grupo: &str,
    destino: &Path,
    com_restritos: bool,
) -> Result<(), Falha> {
    if fs::read_dir(destino)?.next().is_some() {
        return Err("a pasta de destino precisa estar vazia".into());
    }
    let autor = sessao::autor_local(estado).await?;
    let pool = &estado.cfg.pool;
    let (categoria, nome_grupo, grupo_restrito): (i64, String, bool) = sqlx::query_as(
        "SELECT id, nome, quem_ve(id, NULL) IS NOT NULL FROM categorias
         WHERE espaco = 'humano' AND arquivada_em IS NULL AND apagada_em IS NULL
           AND lower(nome) = lower($1)",
    )
    .bind(grupo)
    .fetch_optional(pool)
    .await?
    .ok_or("grupo não encontrado no espaço Humanos")?;
    let todos: Vec<(i64, String, bool)> = sqlx::query_as(
        "SELECT id, nome, quem_ve(NULL, id) IS NOT NULL FROM canais
         WHERE categoria_id = $1 AND arquivado_em IS NULL ORDER BY ordem, lower(nome)",
    )
    .bind(categoria)
    .fetch_all(pool)
    .await?;
    let (mut canais, mut de_fora) = (Vec::new(), Vec::new());
    for (id, nome, restrito) in todos {
        if (restrito || grupo_restrito) && !com_restritos {
            de_fora.push(nome);
        } else {
            canais.push((id, nome));
        }
    }
    let ids: Vec<i64> = canais.iter().map(|c| c.0).collect();
    type Exportado = (i64, i64, String, String, String, Option<String>);
    let documentos: Vec<Exportado> = sqlx::query_as(
        "SELECT d.id, d.canal_id, d.tipo, r.titulo, r.conteudo, d.descricao FROM documentos d
         JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
         WHERE d.canal_id = ANY($1) AND d.arquivado_em IS NULL ORDER BY d.id",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    // O nome do pacote e os caminhos de antes se repetem: é a identidade na próxima importação.
    let do_grupo: Vec<i64> = documentos.iter().map(|d| d.0).collect();
    let nome: Option<String> = sqlx::query_scalar(
        "SELECT pacote FROM origens WHERE documento_id = ANY($1)
         GROUP BY pacote ORDER BY count(*) DESC, pacote LIMIT 1",
    )
    .bind(&do_grupo)
    .fetch_optional(pool)
    .await?;
    let nome = nome.unwrap_or_else(|| formato::slug(&nome_grupo));
    let origens: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT documento_id, caminho, revisar_em FROM origens WHERE pacote = $1")
            .bind(&nome)
            .fetch_all(pool)
            .await?;
    let mut ocupados: HashSet<String> = origens.iter().map(|o| o.1.clone()).collect();
    let origens: HashMap<i64, (String, Option<String>)> =
        origens.into_iter().map(|o| (o.0, (o.1, o.2))).collect();

    let rotulos = rotulos(estado).await?;
    let (mut pastas, mut arquivos, mut problemas) = (Vec::new(), Vec::new(), Vec::new());
    let mut nomes_de_pasta = HashSet::new();
    for (canal, nome_canal) in &canais {
        let base = formato::slug(nome_canal);
        let mut pasta = base.clone();
        let mut n = 1;
        while !nomes_de_pasta.insert(pasta.clone()) {
            n += 1;
            pasta = format!("{base}-{n}");
        }
        for (posicao, d) in documentos.iter().filter(|d| d.1 == *canal).enumerate() {
            let (id, _, tipo, titulo, conteudo, descricao) = d;
            let antes = origens.get(id);
            let caminho = match antes.filter(|o| o.0.split('/').next() == Some(&pasta)) {
                Some(o) => o.0.clone(),
                None => {
                    let base = format!("{pasta}/{:03}-{}", posicao + 1, formato::slug(titulo));
                    let mut caminho = format!("{base}.md");
                    let mut n = 1;
                    while !ocupados.insert(caminho.clone()) {
                        n += 1;
                        caminho = format!("{base}-{n}.md");
                    }
                    caminho
                }
            };
            let texto = redigir(conteudo, &rotulos);
            let descricao = descricao.as_ref().map(|d| redigir(d, &rotulos));
            if let Some(d) = &descricao {
                if d.len() > 160 {
                    problemas.push(format!("{caminho}: descrição passa de 160 bytes"));
                } else if let Some((_, motivo)) = barrado(estado, d).await? {
                    problemas.push(format!("{caminho}, descrição: {motivo}"));
                }
            }
            let cabecalho = Cabecalho {
                titulo: titulo.trim().to_string(),
                tipo: tipo.clone(),
                revisar_em: antes.and_then(|o| o.1.clone()),
                descricao,
            };
            if let Some((linha, motivo)) = barrado(estado, &texto).await? {
                problemas.push(format!("{caminho}, texto linha {linha}: {motivo}"));
            } else if barrado(estado, titulo).await?.is_some() {
                problemas.push(format!("documento {id}: senha no título"));
            }
            let hash = formato::resumo(&cabecalho.titulo, tipo, &texto);
            let arquivo = formato::escrever(&cabecalho, &texto);
            arquivos.push((*id, caminho, hash, cabecalho.revisar_em, arquivo));
        }
        pastas.push(Pasta {
            pasta,
            nome: nome_canal.clone(),
        });
    }
    if !problemas.is_empty() {
        return Err(format!(
            "nada foi exportado; corrija no Lastro antes:\n{}",
            problemas.join("\n")
        )
        .into());
    }

    let criado_em = sqlx::query_scalar("SELECT current_date::text")
        .fetch_one(pool)
        .await?;
    let manifesto = Manifesto {
        formato: FORMATO.into(),
        nome: nome.clone(),
        grupo: nome_grupo.clone(),
        canais: pastas,
        criado_em,
    };
    for p in &manifesto.canais {
        fs::create_dir(destino.join(&p.pasta))?;
    }
    let mut tx = pool.begin().await?;
    for (id, caminho, hash, revisar_em, arquivo) in &arquivos {
        let arquivo = anexos::exportar(&mut tx, destino, *id, arquivo).await?;
        fs::write(destino.join(caminho), arquivo)?;
        let origem = (hash.as_str(), revisar_em.as_deref());
        guardar_origem(&mut tx, &nome, caminho, *id, origem).await?;
    }
    fs::write(
        destino.join("pacote.json"),
        serde_json::to_string_pretty(&manifesto)? + "\n",
    )?;
    let detalhes = json!({ "grupo": nome_grupo, "grupo_id": categoria,
        "arquivos": arquivos.len(), "com_restritos": com_restritos });
    auditar(&mut tx, autor, "pacote.exportado", &nome, detalhes).await?;
    tx.commit().await?;

    println!("exportadas: {} em {} canais", arquivos.len(), canais.len());
    for c in de_fora {
        println!("de fora (restrito, use --com-restritos): {c}");
    }
    if com_restritos {
        println!("atenção: o pacote não leva permissões; restrinja de novo onde importar");
    }
    Ok(())
}

async fn guardar_origem(
    conexao: &mut PgConnection,
    pacote: &str,
    caminho: &str,
    documento: i64,
    (hash, revisar_em): (&str, Option<&str>),
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM origens WHERE pacote = $1 AND documento_id = $2 AND caminho <> $3")
        .bind(pacote)
        .bind(documento)
        .bind(caminho)
        .execute(&mut *conexao)
        .await?;
    sqlx::query(
        // `descricao`: a que o pacote e o Lastro tinham em comum; diferença depois é edição.
        "INSERT INTO origens (pacote, caminho, documento_id, hash, revisar_em, descricao)
         VALUES ($1, $2, $3, $4, $5, (SELECT descricao FROM documentos WHERE id = $3))
         ON CONFLICT (pacote, caminho) DO UPDATE
         SET documento_id = excluded.documento_id, hash = excluded.hash,
             revisar_em = excluded.revisar_em, descricao = excluded.descricao",
    )
    .bind(pacote)
    .bind(caminho)
    .bind(documento)
    .bind(hash)
    .bind(revisar_em)
    .execute(&mut *conexao)
    .await?;
    Ok(())
}

async fn descrever(
    conexao: &mut PgConnection,
    documento: i64,
    descricao: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE documentos SET descricao = $2 WHERE id = $1")
        .bind(documento)
        .bind(descricao)
        .execute(conexao)
        .await?;
    Ok(())
}

async fn auditar(
    conexao: &mut PgConnection,
    ator: i64,
    acao: &str,
    pacote: &str,
    detalhes: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT auditar($1, $2, 'pacote:' || $3, $4)")
        .bind(ator)
        .bind(acao)
        .bind(pacote)
        .bind(detalhes)
        .execute(conexao)
        .await?;
    Ok(())
}

/// Lê um arquivo comum dentro dos limites; `rel` é o que aparece na mensagem.
fn ler_arquivo(caminho: &Path, rel: &str) -> Result<String, String> {
    ler_com_limite(caminho, rel, TAMANHO)
}

fn ler_com_limite(caminho: &Path, rel: &str, limite: u64) -> Result<String, String> {
    let m = fs::symlink_metadata(caminho).map_err(|_| format!("{rel}: não encontrado"))?;
    if !m.is_file() {
        return Err(format!("{rel}: link simbólico ou não é arquivo"));
    }
    let mut texto = Vec::new();
    fs::File::open(caminho)
        .and_then(|f| f.take(limite + 1).read_to_end(&mut texto))
        .map_err(|_| format!("{rel}: não consegui ler"))?;
    if texto.len() as u64 > limite {
        return Err(format!("{rel}: passa de {} KB", limite / 1024));
    }
    String::from_utf8(texto).map_err(|_| format!("{rel}: não é UTF-8"))
}

/// Uma informação a gravar; `canal` é a posição em `Lote::canais`.
pub(crate) struct Entrada {
    pub(crate) caminho: String,
    pub(crate) canal: usize,
    pub(crate) cabecalho: Cabecalho,
    pub(crate) texto: String,
}

/// O que não entra: caminho, linha e motivo, nunca o conteúdo.
pub(crate) struct Barrada {
    pub(crate) caminho: String,
    pub(crate) linha: Option<usize>,
    pub(crate) motivo: String,
}

impl std::fmt::Display for Barrada {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.linha {
            Some(l) => write!(f, "{}, linha {l}: {}", self.caminho, self.motivo),
            None => write!(f, "{}: {}", self.caminho, self.motivo),
        }
    }
}

pub(crate) struct Conflito {
    pub(crate) caminho: String,
    pub(crate) motivo: &'static str,
}

/// O que gravar: um grupo, seus canais e informações.
pub(crate) struct Lote {
    /// Identidade: com o caminho de cada entrada, diz o que é atualização.
    pub(crate) nome: String,
    pub(crate) grupo: String,
    pub(crate) canais: Vec<Pasta>,
    pub(crate) entradas: Vec<Entrada>,
    /// Já recusadas por quem leu; a gravação acrescenta as suas.
    pub(crate) barradas: Vec<Barrada>,
    /// Pasta de onde vêm os bytes das imagens, se houver imagens.
    pub(crate) imagens: Option<(PathBuf, anexos::ImagensPacote)>,
    /// Só da importação pela tela.
    pub(crate) livro: Option<LivroLote>,
}

/// O lote é um livro: marca o canal, consome a prévia e audita como livro, na mesma transação.
pub(crate) struct LivroLote {
    pub(crate) importacao: String,
    pub(crate) sha256: Vec<u8>,
}

pub(crate) struct Opcoes<'a> {
    pub(crate) aplicar: bool,
    pub(crate) quem_ve: Option<&'a str>,
    pub(crate) espaco: &'a str,
    pub(crate) pular_barradas: bool,
    /// Modo dos livros: confere os textos aqui, não mistura canal alheio, descrição editada é
    /// conflito e qualquer conflito ou barrada cancela tudo.
    pub(crate) tudo_ou_nada: bool,
    /// Só da exportação geral: onde o grupo precisa estar.
    pub(crate) pai: Option<Option<i64>>,
}

#[derive(Default)]
pub(crate) struct Resultado {
    pub(crate) novas: Vec<String>,
    pub(crate) atualizadas: Vec<String>,
    pub(crate) iguais: usize,
    pub(crate) conflitos: Vec<Conflito>,
    pub(crate) barradas: Vec<Barrada>,
    /// Caminhos já importados que não vieram desta vez.
    pub(crate) sumiram: Vec<String>,
    pub(crate) gravado: bool,
    /// Grupo gravado.
    pub(crate) categoria: Option<i64>,
}

/// Manifesto, informações, avisos e o que impede importar.
type Lido = (
    Manifesto,
    Vec<Entrada>,
    Vec<String>,
    Vec<Barrada>,
    anexos::ImagensPacote,
);

async fn ler_pacote(estado: &Estado, raiz: &Path, exportacao: bool) -> Result<Lido, Falha> {
    let manifesto = ler_arquivo(&raiz.join("pacote.json"), "pacote.json")?;
    let manifesto: Manifesto = serde_json::from_str(&manifesto)
        .map_err(|e| format!("pacote.json inválido na linha {}", e.line()))?;
    if exportacao && manifesto.formato != tudo::FORMATO_TUDO {
        return Err("esperado um pacote da exportação geral".into());
    }
    if !exportacao && !matches!(manifesto.formato.as_str(), FORMATO | FORMATO_ANTIGO) {
        return Err(
            format!("pacote.json: formato precisa ser {FORMATO} ou {FORMATO_ANTIGO}").into(),
        );
    }
    if !formato::nome_valido(&manifesto.nome) {
        return Err("pacote.json: nome só com minúsculas, números e hífen".into());
    }
    let nomes = [&manifesto.nome, &manifesto.grupo]
        .into_iter()
        .chain(manifesto.canais.iter().map(|c| &c.nome));
    let (mut pastas, mut canais) = (HashSet::new(), HashSet::new());
    for nome in nomes {
        canais::validar(nome, None)?;
        if (exportacao && barrado_no_texto(nome).is_some()) || tem_senha(estado, nome).await? {
            return Err("pacote.json: há uma senha cadastrada num nome".into());
        }
    }
    for c in &manifesto.canais {
        // O nome da pasta aparece nas mensagens e fica gravado como origem.
        if chaves::achar(&c.pasta).is_some() {
            return Err("pacote.json: há uma chave ou token num nome de pasta".into());
        }
        if !formato::nome_valido(&c.pasta) {
            return Err("pacote.json: pasta só com minúsculas, números e hífen".into());
        }
        if !pastas.insert(c.pasta.clone()) || !canais.insert(c.nome.to_lowercase()) {
            return Err("pacote.json: canal repetido".into());
        }
    }

    let mut imagens = HashMap::new();
    let (mut entradas, mut avisos, mut barradas) = (Vec::new(), Vec::new(), Vec::new());
    for e in fs::read_dir(raiz)? {
        let e = e?;
        let nome = e.file_name().to_string_lossy().into_owned();
        if nome.starts_with('.') || nome == "pacote.json" {
            continue;
        }
        if e.file_type()?.is_symlink() {
            return Err("há um link simbólico na raiz do pacote".into());
        }
        if nome == "_imagens" && manifesto.formato != FORMATO_ANTIGO && e.file_type()?.is_dir() {
            continue;
        }
        if !pastas.contains(&nome) {
            avisos.push("há item na raiz fora do manifesto, ignorado".to_string());
        }
    }
    for (canal, c) in manifesto.canais.iter().enumerate() {
        let pasta = raiz.join(&c.pasta);
        match fs::symlink_metadata(&pasta) {
            Ok(m) if m.is_dir() => {}
            // Uma pasta vazia pode ter sumido no armazenamento de objetos.
            Err(e) if exportacao && e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return Err(format!("{}: a pasta não existe ou é link simbólico", c.pasta).into()),
        }
        let mut arquivos = Vec::new();
        for e in fs::read_dir(&pasta)? {
            let e = e?;
            let nome = e.file_name().to_string_lossy().into_owned();
            if nome.starts_with('.') {
                continue;
            }
            if e.file_type()?.is_symlink() {
                return Err(format!("{}: há um link simbólico", c.pasta).into());
            }
            match nome.strip_suffix(".md") {
                Some(base) if formato::nome_valido(base) => arquivos.push(nome),
                _ => avisos.push(format!(
                    "{}: item que não é .md com nome válido, ignorado",
                    c.pasta
                )),
            }
        }
        arquivos.sort();
        for nome in arquivos {
            if !exportacao && entradas.len() + barradas.len() >= ARQUIVOS {
                return Err("mais de 1.000 arquivos no pacote".into());
            }
            let caminho = format!("{}/{nome}", c.pasta);
            if tem_senha(estado, &caminho).await? {
                return Err("há uma senha cadastrada num nome de arquivo".into());
            }
            // Antes de ler: as mensagens seguintes repetem o caminho.
            if chaves::achar(&caminho).is_some() {
                return Err("há uma chave ou token num nome de arquivo".into());
            }
            let limite = if exportacao {
                tudo::TAMANHO_NOTA
            } else {
                TAMANHO
            };
            let arquivo = ler_com_limite(&pasta.join(&nome), &caminho, limite)?;
            let lido = if exportacao {
                formato::ler_exportacao(&arquivo)
            } else {
                formato::ler(&arquivo)
            };
            let (cabecalho, texto, desconhecidas) = match lido {
                Ok(lido) => lido,
                Err(m) => {
                    barradas.push(Barrada {
                        caminho,
                        linha: None,
                        motivo: m.to_string(),
                    });
                    continue;
                }
            };
            if !exportacao {
                for n in desconhecidas {
                    avisos.push(format!("{caminho}, linha {n}: chave desconhecida"));
                }
            }
            // As linhas do cabeçalho contam na numeração que a mensagem mostra.
            let antes = arquivo[..arquivo.len() - texto.len()].matches('\n').count();
            let no_cabecalho = &arquivo[..arquivo.len() - texto.len()];
            let restaurado;
            let mut achado = barrado(estado, no_cabecalho).await?;
            if exportacao && achado.is_none() {
                achado = barrado(estado, texto).await?;
            }
            let texto = if exportacao {
                restaurado = tudo::desfazer_links(no_cabecalho, texto)?;
                &restaurado
            } else {
                texto
            };
            if exportacao && achado.is_none() {
                achado = barrado(estado, &cabecalho.titulo).await?;
            }
            // Sozinha também: em `descricao: Senha: x` o critério de linha não vê o nome.
            if let (None, Some(d)) = (achado, &cabecalho.descricao)
                && let Some((_, motivo)) = barrado(estado, d).await?
            {
                let n = no_cabecalho
                    .lines()
                    .position(|l| l.trim_start().starts_with("descricao"))
                    .map_or(1, |i| i + 1);
                achado = Some((n, motivo));
            }
            let achado = match achado {
                Some(a) => Some(a),
                None => barrado(estado, texto)
                    .await?
                    .map(|(n, motivo)| (n + antes, motivo)),
            };
            let texto = if manifesto.formato != FORMATO_ANTIGO {
                anexos::ler_referencias(raiz, texto, &caminho, &mut imagens).await?
            } else {
                texto.to_string()
            };
            let medidas = Texto {
                titulo: cabecalho.titulo.clone(),
                conteudo: texto.to_string(),
                resumo: String::new(),
            }
            .medidas();
            if let Some((linha, motivo)) = achado {
                barradas.push(Barrada {
                    caminho,
                    linha: Some(linha),
                    motivo: motivo.into(),
                });
            } else if medidas.is_err() {
                barradas.push(Barrada {
                    caminho,
                    linha: None,
                    motivo: "título longo demais".into(),
                });
            } else {
                entradas.push(Entrada {
                    caminho,
                    canal,
                    cabecalho,
                    texto,
                });
            }
        }
    }
    // Imagem de nota barrada não é conferida nem gravada.
    imagens.retain(|_, (dono, ..)| entradas.iter().any(|e| e.caminho == *dono));
    Ok((manifesto, entradas, avisos, barradas, imagens))
}

pub(crate) async fn importar(
    estado: &Estado,
    raiz: &Path,
    aplicar: bool,
    quem_ve: Option<&str>,
    espaco: &str,
    pular_barradas: bool,
) -> Result<(), Falha> {
    importar_pacote(estado, raiz, aplicar, quem_ve, espaco, pular_barradas, None)
        .await
        .map(|_| ())
}

async fn importar_pacote(
    estado: &Estado,
    raiz: &Path,
    aplicar: bool,
    quem_ve: Option<&str>,
    espaco: &str,
    pular_barradas: bool,
    exportacao: Option<Option<i64>>,
) -> Result<i64, Falha> {
    if espaco == "ia" && quem_ve.is_some() {
        return Err("o espaço IA não tem quem vê: tire o --quem-ve".into());
    }
    let (manifesto, entradas, avisos, barradas, imagens) =
        ler_pacote(estado, raiz, exportacao.is_some()).await?;
    let autor = sessao::autor_local(estado).await?;
    let eu = Autenticado {
        token: String::new(),
        sessao: sessao::sessao_local(autor),
    };
    let lote = Lote {
        nome: manifesto.nome,
        grupo: manifesto.grupo,
        canais: manifesto.canais,
        entradas,
        barradas,
        imagens: Some((raiz.to_path_buf(), imagens)),
        livro: None,
    };
    let opcoes = Opcoes {
        aplicar,
        quem_ve,
        espaco,
        pular_barradas,
        tudo_ou_nada: false,
        pai: exportacao,
    };
    let r = gravar(estado, &eu, lote, &opcoes, |r| relatar(r, &avisos)).await?;
    if !r.barradas.is_empty() && !pular_barradas {
        return Err("nada foi gravado: há arquivo barrado".into());
    }
    if !aplicar {
        println!("nada foi gravado; repita com --aplicar");
        return Ok(0);
    }
    println!("gravado");
    r.categoria.ok_or_else(|| "nada foi gravado".into())
}

fn relatar(r: &Resultado, avisos: &[String]) {
    println!(
        "novas: {}; atualizadas: {}; iguais: {}; em conflito: {}; barradas: {}",
        r.novas.len(),
        r.atualizadas.len(),
        r.iguais,
        r.conflitos.len(),
        r.barradas.len()
    );
    for c in &r.novas {
        println!("nova: {c}");
    }
    for c in &r.atualizadas {
        println!("atualizada: {c}");
    }
    for c in &r.conflitos {
        println!("conflito: {}: {}", c.caminho, c.motivo);
    }
    for c in &r.sumiram {
        println!("não está mais no pacote (fica como está): {c}");
    }
    for a in avisos {
        println!("aviso: {a}");
    }
    for b in &r.barradas {
        println!("barrada: {b}");
    }
}

/// O filtro e os limites que `ler_pacote` aplica, para quem monta as entradas em memória.
async fn conferir(estado: &Estado, e: &Entrada) -> Result<Option<Barrada>, Falha> {
    let barrada = |linha, motivo: &str| {
        Ok(Some(Barrada {
            caminho: e.caminho.clone(),
            linha,
            motivo: motivo.into(),
        }))
    };
    let c = &e.cabecalho;
    let medidas = Texto {
        titulo: c.titulo.clone(),
        conteudo: e.texto.clone(),
        resumo: String::new(),
    }
    .medidas();
    if medidas.is_err() || e.texto.len() as u64 > TAMANHO {
        return barrada(None, "título ou texto longo demais");
    }
    let descricao = c.descricao.as_deref().unwrap_or_default();
    if descricao.len() > 160 {
        return barrada(None, "descrição passa de 160 bytes");
    }
    if barrado_no_livro(estado, &c.titulo).await?.is_some() {
        return barrada(None, "senha ou chave no título");
    }
    if let Some((_, motivo)) = barrado_no_livro(estado, descricao).await? {
        return barrada(None, motivo);
    }
    match barrado_no_livro(estado, &e.texto).await? {
        Some((linha, motivo)) => barrada(Some(linha), motivo),
        None => Ok(None),
    }
}

/// Grava um lote numa transação só, sem ler pasta nem imprimir (imagens à parte). `antes`
/// recebe o que foi classificado, antes de qualquer escrita; o que volta diz se gravou.
/// Quem chama já conferiu se `eu` pode escrever no espaço.
pub(crate) async fn gravar(
    estado: &Estado,
    eu: &Autenticado,
    lote: Lote,
    opcoes: &Opcoes<'_>,
    antes: impl FnOnce(&Resultado),
) -> Result<Resultado, Falha> {
    let Lote {
        nome,
        grupo: nome_grupo,
        canais: pastas,
        entradas,
        mut barradas,
        imagens,
        livro,
    } = lote;
    let Opcoes {
        aplicar,
        quem_ve,
        espaco,
        pular_barradas,
        tudo_ou_nada,
        pai: exportacao,
    } = *opcoes;
    let (raiz, mut imagens) = imagens.unwrap_or_default();
    let autor = eu.sessao.usuario;
    let mut conferidas = Vec::new();
    for e in &entradas {
        let barrada = if e.canal >= pastas.len() {
            Some(Barrada {
                caminho: e.caminho.clone(),
                linha: None,
                motivo: "canal inexistente no lote".into(),
            })
        } else if tudo_ou_nada {
            conferir(estado, e).await?
        } else {
            None
        };
        match barrada {
            Some(b) => barradas.push(b),
            None => conferidas.push(e),
        }
    }
    if tudo_ou_nada {
        for n in [&nome_grupo]
            .into_iter()
            .chain(pastas.iter().map(|c| &c.nome))
        {
            canais::validar(n, None)?;
            if barrado(estado, n).await?.is_some() {
                return Err("há uma senha ou chave num nome".into());
            }
        }
    }
    // Antes da trava: com ela presa, pedir outra conexão pode esgotar o pool e parar tudo.
    let rotulos = rotulos(estado).await?;
    // Outra importação do mesmo pacote espera: sem isto, duas criariam tudo em dobro.
    // Mesma fila das permissões: o grupo novo nasce com lista, e duas importações não criam em dobro.
    let mut m = Mudanca::abrir(estado, eu).await?;
    // De novo, na transação que grava. A emergência alcança tudo; o que pode ter mudado é ela.
    let ativo: bool = sqlx::query_scalar("SELECT ativo FROM usuarios WHERE id = $1 FOR SHARE")
        .bind(autor)
        .fetch_one(&mut *m.tx)
        .await?;
    if !ativo {
        return Err(if eu.sessao.emergencia {
            "a conta de emergência foi desativada".into()
        } else {
            "a conta foi desativada".into()
        });
    }

    if livro.is_some() && !m.ator.administrador {
        return Err("só administrador importa livro".into());
    }

    let quem_ve = quem_ve.map(|q| (q != "todos").then_some(q));
    let grupo: Option<(i64, Option<String>, bool, Option<i64>)> = sqlx::query_as(
        "SELECT id, quem_ve(id, NULL), arquivada_em IS NOT NULL, pai_id FROM categorias
         WHERE espaco = $2 AND apagada_em IS NULL AND lower(nome) = lower($1)",
    )
    .bind(&nome_grupo)
    .bind(espaco)
    .fetch_optional(&mut *m.tx)
    .await?;
    if let Some((_, atual, arquivado, pai)) = &grupo {
        if exportacao.is_some_and(|esperado| esperado != *pai) {
            return Err("o grupo já existe em outro lugar".into());
        }
        if *arquivado {
            return Err("o grupo do pacote está arquivado".into());
        }
        if quem_ve
            .is_some_and(|q| q.map(str::to_lowercase) != atual.as_ref().map(|a| a.to_lowercase()))
        {
            return Err(
                "o grupo já existe com outro \"quem vê\"; a importação não muda permissão".into(),
            );
        }
    }

    let no_outro: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM origens o JOIN documentos d ON d.id = o.documento_id
         JOIN canais c ON c.id = d.canal_id JOIN categorias g ON g.id = c.categoria_id
         WHERE o.pacote = $1 AND g.espaco <> $2 AND g.apagada_em IS NULL)",
    )
    .bind(&nome)
    .bind(espaco)
    .fetch_one(&mut *m.tx)
    .await?;
    if no_outro {
        return Err(
            "este pacote já foi importado no outro espaço; use o mesmo --espaco ou outro nome de pacote"
                .into(),
        );
    }

    // O resumo do texto não muda quando trocam só o arquivo de imagem.
    type Existente = (String, Option<String>, Vec<u8>, bool, bool);
    let existentes: Vec<Existente> = sqlx::query_as(
        "SELECT a.id, o.caminho, a.sha256, a.apagado_em IS NULL,
                coalesce(canal_apagado(d.canal_id), false)
         FROM anexos a LEFT JOIN documentos d ON d.id = a.documento_id
         LEFT JOIN origens o ON o.documento_id = a.documento_id AND o.pacote = $1
         WHERE a.id = ANY($2) FOR UPDATE OF a",
    )
    .bind(&nome)
    .bind(imagens.keys().collect::<Vec<_>>())
    .fetch_all(&mut *m.tx)
    .await?;
    for (id, origem, hash, ativa, no_apagado) in existentes {
        if no_apagado {
            return Err(
                "há imagem deste pacote num grupo apagado; restaure o grupo antes (docs/canais.md)"
                    .into(),
            );
        }
        let Some((pagina, _, esperado)) = imagens.remove(&id) else {
            return Err("origem de imagem ambígua".into());
        };
        if !ativa || origem.as_ref() != Some(&pagina) || hash != esperado {
            return Err("conflito de imagem no pacote".into());
        }
    }

    let mut r = Resultado::default();
    // Modo livro: canal que já existe só serve se veio deste mesmo lote.
    if tudo_ou_nada && let Some((categoria, ..)) = &grupo {
        for c in &pastas {
            let alheio: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM canais c WHERE c.categoria_id = $1
                   AND lower(c.nome) = lower($2)
                   AND (c.arquivado_em IS NOT NULL OR NOT EXISTS (SELECT FROM origens o
                     JOIN documentos d ON d.id = o.documento_id
                     WHERE d.canal_id = c.id AND o.pacote = $3)))",
            )
            .bind(categoria)
            .bind(&c.nome)
            .bind(&nome)
            .fetch_one(&mut *m.tx)
            .await?;
            if alheio {
                r.conflitos.push(Conflito {
                    caminho: c.pasta.clone(),
                    motivo: "já existe um canal com esse nome que não é desta importação",
                });
            }
        }
    }

    // Modo livro: o que já veio deste lote fica onde está; outro destino dividiria o livro.
    if tudo_ou_nada {
        let origens: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT o.caminho, c.categoria_id, c.nome FROM origens o
             JOIN documentos d ON d.id = o.documento_id JOIN canais c ON c.id = d.canal_id
             WHERE o.pacote = $1 AND NOT canal_apagado(c.id) ORDER BY o.caminho",
        )
        .bind(&nome)
        .fetch_all(&mut *m.tx)
        .await?;
        for (caminho, categoria, canal) in origens {
            let destino = conferidas.iter().find(|e| e.caminho == caminho);
            let mesmo = |c: &Pasta| c.nome.to_lowercase() == canal.to_lowercase();
            let fica = grupo.as_ref().is_some_and(|g| g.0 == categoria)
                && match destino {
                    Some(e) => mesmo(&pastas[e.canal]),
                    None => pastas.iter().any(mesmo),
                };
            if !fica {
                r.conflitos.push(Conflito {
                    caminho,
                    motivo: "já importada em outro canal",
                });
            }
        }
    }

    let mut novas = Vec::new();
    let (mut atualizadas, mut so_origem) = (Vec::new(), Vec::new());
    let mut descritas = Vec::new();
    for &e in &conferidas {
        let origem: Option<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
            // Página de grupo apagado não conta: entra de novo.
            "SELECT o.documento_id, o.hash, o.revisar_em, o.descricao FROM origens o
             JOIN documentos d ON d.id = o.documento_id
             WHERE o.pacote = $1 AND o.caminho = $2 AND NOT canal_apagado(d.canal_id)",
        )
        .bind(&nome)
        .bind(&e.caminho)
        .fetch_optional(&mut *m.tx)
        .await?;
        let Some((documento, hash_antes, revisar_antes, importada)) = origem else {
            novas.push(e);
            continue;
        };
        type Atual = (String, String, String, i32, bool, Option<String>);
        let (tipo, titulo, conteudo, numero, arquivado, descricao): Atual = sqlx::query_as(
            "SELECT d.tipo, r.titulo, r.conteudo, d.revisao_atual, d.arquivado_em IS NOT NULL,
                        d.descricao
                 FROM documentos d
                 JOIN revisoes r ON r.documento_id = d.id AND r.numero = d.revisao_atual
                 WHERE d.id = $1 FOR NO KEY UPDATE OF d",
        )
        .bind(documento)
        .fetch_one(&mut *m.tx)
        .await?;
        let d = Documento {
            id: documento,
            tipo,
            titulo,
            conteudo,
            numero,
        };
        let aqui = formato::resumo(&d.titulo, &d.tipo, &redigir(&d.conteudo, &rotulos));
        let la = formato::resumo(&e.cabecalho.titulo, &e.cabecalho.tipo, &e.texto);
        let mut conflito = |motivo| {
            r.conflitos.push(Conflito {
                caminho: e.caminho.clone(),
                motivo,
            });
        };
        if arquivado {
            conflito("arquivada no Lastro");
        } else if tudo_ou_nada && descricao != e.cabecalho.descricao && descricao != importada {
            conflito("descrição editada no Lastro");
        } else if aqui == la {
            if descricao == e.cabecalho.descricao {
                r.iguais += 1;
            } else {
                descritas.push((e, d.id));
            }
            if hash_antes != la || revisar_antes != e.cabecalho.revisar_em {
                so_origem.push((e, d.id, la));
            }
        } else if aqui != hash_antes {
            conflito("editada no Lastro");
        } else if d.conteudo.contains("{{secret:") {
            // Gravar o texto do pacote apagaria a referência ao cofre.
            conflito("tem senha no cofre, edite pela tela");
        } else if d.tipo != e.cabecalho.tipo {
            barradas.push(Barrada {
                caminho: e.caminho.clone(),
                linha: None,
                motivo: "o tipo de uma informação não muda".into(),
            });
        } else {
            atualizadas.push((e, d, la));
        }
    }
    let no_pacote: HashSet<&str> = entradas
        .iter()
        .map(|e| e.caminho.as_str())
        .chain(barradas.iter().map(|b| b.caminho.as_str()))
        .collect();
    let conhecidas: Vec<String> =
        sqlx::query_scalar("SELECT caminho FROM origens WHERE pacote = $1 ORDER BY caminho")
            .bind(&nome)
            .fetch_all(&mut *m.tx)
            .await?;
    r.sumiram = conhecidas
        .iter()
        .filter(|c| !no_pacote.contains(c.as_str()))
        .cloned()
        .collect();
    r.novas = novas.iter().map(|e| e.caminho.clone()).collect();
    r.atualizadas = atualizadas
        .iter()
        .map(|a| a.0)
        .chain(descritas.iter().map(|d| d.0))
        .map(|e| e.caminho.clone())
        .collect();
    r.barradas = barradas;
    antes(&r);
    let barrados = (aplicar && !r.barradas.is_empty()).then(|| {
        // Sem nome de pacote nem de grupo: o id é o que decide quem vê o evento.
        json!({ "origem": "pacote", "arquivos": r.barradas.len(),
                "grupo_id": grupo.as_ref().map(|g| g.0) })
    });
    let barra = !r.barradas.is_empty() && (tudo_ou_nada || !pular_barradas);
    // Sair sem `commit` desfaz a transação.
    if !aplicar || barra || (tudo_ou_nada && !r.conflitos.is_empty()) {
        // A auditoria usa outra conexão: solta a trava antes.
        drop(m);
        if let Some(d) = barrados {
            sessao::auditar(estado, Some(autor), "texto.barrado", d).await?;
        }
        return Ok(r);
    }

    let categoria = match grupo {
        Some((id, ..)) => id,
        None if let Some(Some(pai)) = exportacao => {
            canais::validar(&nome_grupo, None)?;
            canais::inserir_categoria(&mut m.tx, &nome_grupo, 0, autor, espaco, Some(pai)).await?
        }
        // Como na tela: grupo da IA não tem lista.
        None if espaco == "ia" => {
            canais::validar(&nome_grupo, None)?;
            canais::inserir_categoria(&mut m.tx, &nome_grupo, 0, autor, espaco, None).await?
        }
        None => {
            let quem = quem_ve
                .ok_or("grupo novo: diga quem vê com --quem-ve todos ou --quem-ve \"<grupo>\"")?;
            canais::validar(&nome_grupo, quem)?;
            let id =
                canais::inserir_categoria(&mut m.tx, &nome_grupo, 0, autor, "humano", None).await?;
            canais::grupo_novo(estado, &mut m, id, quem).await?;
            id
        }
    };
    let mut mudou = !(novas.is_empty()
        && atualizadas.is_empty()
        && so_origem.is_empty()
        && descritas.is_empty());
    let mut destinos = Vec::new();
    for (ordem, c) in (0..).zip(&pastas) {
        let existente: Option<(i64, bool)> = sqlx::query_as(
            "SELECT id, arquivado_em IS NOT NULL FROM canais WHERE categoria_id = $1 AND lower(nome) = lower($2)",
        )
        .bind(categoria)
        .bind(&c.nome)
        .fetch_optional(&mut *m.tx)
        .await?;
        // 0: canal arquivado sem informação nova; ninguém usa este destino.
        destinos.push(match existente {
            Some((id, false)) => id,
            Some(_) if !novas.iter().any(|e| pastas[e.canal].pasta == c.pasta) => 0,
            Some(_) => return Err(format!("{}: o canal está arquivado", c.pasta).into()),
            None => {
                mudou = true;
                canais::inserir_canal(&mut m.tx, categoria, &c.nome, ordem, autor).await?
            }
        });
    }
    let resumo = match &livro {
        Some(_) => "Importado de um livro".to_string(),
        None => format!("Importado do pacote {nome}"),
    };
    let texto = |e: &Entrada| Texto {
        titulo: e.cabecalho.titulo.clone(),
        conteudo: e.texto.clone(),
        resumo: resumo.clone(),
    };
    for e in &novas {
        anexos::importar(&mut m.tx, &raiz, autor, (&e.caminho, &e.texto), &imagens).await?;
        let id = documentos::inserir(
            &mut m.tx,
            destinos[e.canal],
            &e.cabecalho.tipo,
            autor,
            &texto(e),
        )
        .await?;
        descrever(&mut m.tx, id, e.cabecalho.descricao.as_deref()).await?;
        let hash = formato::resumo(&e.cabecalho.titulo, &e.cabecalho.tipo, &e.texto);
        guardar_origem(
            &mut m.tx,
            &nome,
            &e.caminho,
            id,
            (&hash, e.cabecalho.revisar_em.as_deref()),
        )
        .await?;
    }
    for (e, d, hash) in &atualizadas {
        anexos::importar(&mut m.tx, &raiz, autor, (&e.caminho, &e.texto), &imagens).await?;
        let linhas = documentos::contagem(&d.conteudo, &e.texto).await?;
        documentos::gravar(&mut m.tx, d.id, d.numero, autor, &texto(e), linhas, None).await?;
        if (exportacao.is_some() || tudo_ou_nada) && espaco == "ia" {
            sqlx::query("UPDATE documentos SET estado_revisao = 'nao_revisado' WHERE id = $1")
                .bind(d.id)
                .execute(&mut *m.tx)
                .await?;
        }
        documentos::manter_fontes(&mut m.tx, d.id, d.numero, d.numero).await?;
        descrever(&mut m.tx, d.id, e.cabecalho.descricao.as_deref()).await?;
        guardar_origem(
            &mut m.tx,
            &nome,
            &e.caminho,
            d.id,
            (hash, e.cabecalho.revisar_em.as_deref()),
        )
        .await?;
    }
    for (e, id) in &descritas {
        descrever(&mut m.tx, *id, e.cabecalho.descricao.as_deref()).await?;
        sqlx::query("UPDATE origens SET descricao = $3 WHERE pacote = $1 AND documento_id = $2")
            .bind(&nome)
            .bind(*id)
            .bind(e.cabecalho.descricao.as_deref())
            .execute(&mut *m.tx)
            .await?;
    }
    for (e, id, hash) in &so_origem {
        guardar_origem(
            &mut m.tx,
            &nome,
            &e.caminho,
            *id,
            (hash, e.cabecalho.revisar_em.as_deref()),
        )
        .await?;
    }
    if let Some(l) = &livro {
        for &canal in &destinos {
            sqlx::query("UPDATE canais SET livro = $2, livro_sha256 = $3 WHERE id = $1")
                .bind(canal)
                .bind(&nome)
                .bind(&l.sha256)
                .execute(&mut *m.tx)
                .await?;
            if mudou {
                let sha256: String = l.sha256.iter().map(|b| format!("{b:02x}")).collect();
                let detalhes = json!({ "grupo_id": categoria, "novas": novas.len(),
                    "atualizadas": r.atualizadas.len(), "sha256": sha256 });
                let objeto = format!("canal:{canal}");
                fila::auditar(&mut m.tx, autor, "livro.importado", &objeto, detalhes).await?;
            }
        }
        // Duas aplicações da mesma prévia: a segunda não acha a linha e desfaz tudo.
        let consumidas = sqlx::query(
            "DELETE FROM importacoes WHERE id = $1 AND autor_id = $2 AND estado = 'pronta'",
        )
        .bind(&l.importacao)
        .bind(autor)
        .execute(&mut *m.tx)
        .await?
        .rows_affected();
        if consumidas != 1 {
            return Err("a importação não existe mais".into());
        }
    } else if mudou {
        let detalhes = json!({ "grupo": nome_grupo, "grupo_id": categoria, "novas": novas.len(), "atualizadas": r.atualizadas.len(), "conflitos": r.conflitos.len() });
        auditar(&mut m.tx, autor, "pacote.importado", &nome, detalhes).await?;
    }
    m.tx.commit().await?;
    if let Some(d) = barrados {
        sessao::auditar(estado, Some(autor), "texto.barrado", d).await?;
    }
    r.gravado = true;
    r.categoria = Some(categoria);
    Ok(r)
}
