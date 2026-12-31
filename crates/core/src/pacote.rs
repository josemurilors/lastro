//! Formato `lastro-pacote/1` (docs/pacote.md): cabeçalho, nomes de arquivo e o que não pode sair
//! nem entrar. Sem E/S.

use sha2::{Digest, Sha256};

/// Cabeçalho de uma informação.
#[derive(Debug, Clone, PartialEq)]
pub struct Cabecalho {
    pub titulo: String,
    /// `doc`, `runbook` ou `registro`.
    pub tipo: String,
    pub revisar_em: Option<String>,
    /// Uma linha, até 160 bytes.
    pub descricao: Option<String>,
}

/// Separa cabeçalho e texto. O texto volta byte a byte; o último item são as linhas (a partir
/// de 1) com chave desconhecida. O erro diz o que corrigir sem repetir o conteúdo.
pub fn ler(arquivo: &str) -> Result<(Cabecalho, &str, Vec<usize>), String> {
    ler_cabecalho(arquivo, false)
}

/// Lê o cabeçalho da exportação geral, com valores de texto entre aspas YAML/JSON.
pub fn ler_exportacao(arquivo: &str) -> Result<(Cabecalho, &str, Vec<usize>), String> {
    ler_cabecalho(arquivo, true)
}

fn ler_cabecalho(arquivo: &str, exportacao: bool) -> Result<(Cabecalho, &str, Vec<usize>), String> {
    let mut linhas = arquivo.split_inclusive('\n');
    let abre = linhas.next().unwrap_or_default();
    if abre.trim_end() != "---" {
        return Err("linha 1: esperado ---".into());
    }
    let mut posicao = abre.len();
    let (mut titulo, mut tipo, mut revisar_em) = (None, None, None);
    let mut descricao: Option<String> = None;
    let mut desconhecidas = Vec::new();
    for (i, linha) in linhas.enumerate() {
        posicao += linha.len();
        let linha = linha.trim_end();
        if linha == "---" {
            let titulo: String = titulo.ok_or("cabeçalho sem titulo")?;
            if titulo.is_empty() {
                return Err("titulo vazio".into());
            }
            let tipo: String = tipo.unwrap_or_else(|| "doc".into());
            if !["doc", "runbook", "registro"].contains(&tipo.as_str()) {
                return Err("tipo desconhecido: use doc, runbook ou registro".into());
            }
            let cabecalho = Cabecalho {
                titulo,
                tipo,
                revisar_em,
                descricao: descricao.filter(|d| !d.is_empty()),
            };
            if cabecalho.descricao.as_ref().is_some_and(|d| d.len() > 160) {
                return Err("descricao passa de 160 bytes".into());
            }
            return Ok((cabecalho, &arquivo[posicao..], desconhecidas));
        }
        let (chave, valor) = linha
            .split_once(':')
            .ok_or_else(|| format!("linha {}: esperado chave: valor", i + 2))?;
        let valor = if exportacao && matches!(chave, "titulo" | "tipo" | "descricao") {
            serde_json::from_str::<Option<String>>(valor.trim())
                .map_err(|_| format!("linha {}: texto entre aspas esperado", i + 2))?
                .unwrap_or_default()
        } else {
            valor.trim().to_string()
        };
        match chave.trim() {
            "titulo" => titulo = Some(valor),
            "tipo" => tipo = Some(valor),
            "revisar_em" => revisar_em = Some(valor),
            "descricao" => descricao = Some(valor),
            _ => desconhecidas.push(i + 2),
        }
    }
    Err("cabeçalho sem o --- final".into())
}

/// Monta o arquivo que `ler` entende. Título, `revisar_em` e `descricao` viram uma linha, sem pontas vazias.
pub fn escrever(c: &Cabecalho, texto: &str) -> String {
    let linha = |s: &str| s.replace(['\r', '\n'], " ").trim().to_string();
    let revisar = c
        .revisar_em
        .as_ref()
        .map(|r| format!("revisar_em: {}\n", linha(r)))
        .unwrap_or_default();
    let descricao = c
        .descricao
        .as_ref()
        .map(|d| format!("descricao: {}\n", linha(d)))
        .unwrap_or_default();
    format!(
        "---\ntitulo: {}\ntipo: {}\n{revisar}{descricao}---\n{texto}",
        linha(&c.titulo),
        c.tipo
    )
}

/// Nome de pasta ou arquivo a partir de um título: minúsculas sem acento, números e hífen.
pub fn slug(texto: &str) -> String {
    let mut saida = String::new();
    for c in texto.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' | 'ë' => 'e',
            'í' | 'î' | 'ì' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
            'ú' | 'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            saida.push(c);
        } else if !saida.is_empty() && !saida.ends_with('-') {
            saida.push('-');
        }
        if saida.len() >= 60 {
            break;
        }
    }
    let saida = saida.trim_end_matches('-');
    if saida.is_empty() {
        "sem-titulo".into()
    } else {
        saida.into()
    }
}

/// Aceita só o que `slug` produziria: sem `.`, `/` nem maiúsculas.
pub fn nome_valido(nome: &str) -> bool {
    !nome.is_empty()
        && nome.len() <= 80
        && nome
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Linhas (a partir de 1) como `Senha: abc`, fora de código e sem `||`. É o mesmo critério de
/// `suspeitas` em `web/src/blocos.ts`; o aviso `[senha no cofre: …]` não conta.
pub fn linhas_suspeitas(texto: &str) -> Vec<usize> {
    let mut cerca = None;
    let mut achadas = Vec::new();
    for (i, linha) in texto.split('\n').enumerate() {
        let linha = linha.trim_start();
        if let Some(c) = ['`', '~']
            .into_iter()
            .find(|&c| linha.starts_with(&String::from(c).repeat(3)))
        {
            cerca = match cerca {
                None => Some(c),
                Some(aberta) if aberta == c => None,
                outra => outra,
            };
            continue;
        }
        if cerca.is_some() {
            continue;
        }
        let linha = linha.strip_prefix(['-', '*']).unwrap_or(linha);
        let Some((nome, valor)) = linha.split_once(':') else {
            continue;
        };
        let (nome, valor) = (nome.trim().to_lowercase(), valor.trim());
        let pin = nome
            .split(|c: char| !c.is_alphanumeric())
            .any(|p| p.ends_with("pin"));
        let de_senha = pin
            || ["senha", "password", "chave"]
                .iter()
                .any(|n| nome.contains(n));
        let protegido = ["{{secret:", "||", "[senha no cofre:"]
            .iter()
            .any(|p| valor.trim_start_matches(['*', ' ']).starts_with(p));
        let valor_vazio = valor.trim_matches(['*', ' ']).is_empty();
        if nome.chars().count() <= 40 && de_senha && !protegido && !valor_vazio {
            achadas.push(i + 1);
        }
    }
    achadas
}

/// Identidade do conteúdo de uma informação, para saber se ela mudou de um lado ou do outro.
pub fn resumo(titulo: &str, tipo: &str, texto: &str) -> String {
    let mut h = Sha256::new();
    for parte in [titulo.trim(), tipo, texto] {
        h.update((parte.len() as u64).to_le_bytes());
        h.update(parte.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod testes {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn le_o_exemplo_do_contrato() {
        let a =
            "---\ntitulo: Como pedir: para uma IA\nrevisar_em: 2027-06\ndono: x\n---\nTexto\n---\n";
        let (c, texto, desconhecidas) = ler(a).unwrap();
        assert_eq!(c.titulo, "Como pedir: para uma IA");
        assert_eq!(
            (c.tipo.as_str(), c.revisar_em.as_deref()),
            ("doc", Some("2027-06"))
        );
        assert_eq!((texto, desconhecidas), ("Texto\n---\n", vec![4]));
        for ruim in [
            "Texto",
            "---\ntitulo: a\n",
            "---\ntipo: doc\n---\n",
            "---\nsolto\n---\n",
        ] {
            assert!(ler(ruim).is_err(), "{ruim:?}");
        }
    }

    #[test]
    fn descricao_vai_ate_160_bytes() {
        let nota = |d: &str| format!("---\ntitulo: a\ndescricao: {d}\n---\nx");
        let no_limite = "é".repeat(80);
        assert_eq!(
            ler(&nota(&no_limite)).unwrap().0.descricao,
            Some(no_limite.clone())
        );
        assert!(ler(&nota(&format!("{no_limite}a"))).is_err());
        assert_eq!(ler(&nota("")).unwrap().0.descricao, None);
    }

    #[test]
    fn aponta_senha_as_claras() {
        // Os casos de web/testes/blocos.test.ts, mais o aviso que a exportação escreve.
        let md = "Senha: abc\n- PIN do cofre: 12\nsenha: ||x||\nSenha: {{secret:0a1b2c3d}}\n```\nsenha: y\n```";
        assert_eq!(linhas_suspeitas(md), [1, 2]);
        assert_eq!(linhas_suspeitas("**Senha**: abc"), [1]);
        assert!(
            linhas_suspeitas("Senha: [senha no cofre: x]\n**Senha:** \nOpinião: boa").is_empty()
        );
    }

    proptest! {
        #[test]
        fn o_que_se_escreve_se_le(
            titulo in "[a-zA-Zá:|#-][a-zA-Z0-9á :|#-]{0,40}[a-z0-9]",
            tipo in prop::sample::select(vec!["doc", "runbook", "registro"]),
            revisar_em in prop::option::of("[0-9]{4}-[0-9]{2}"),
            descricao in prop::option::of("[a-zá][a-z0-9á :|#-]{0,40}[a-z0-9]"),
            texto in "(?s).{0,200}",
        ) {
            let c = Cabecalho { titulo, tipo: tipo.into(), revisar_em, descricao };
            let arquivo = escrever(&c, &texto);
            let (lido, corpo, desconhecidas) = ler(&arquivo).unwrap();
            prop_assert_eq!(lido, c);
            prop_assert_eq!(corpo, texto);
            prop_assert!(desconhecidas.is_empty());
        }

        #[test]
        fn slug_sempre_serve_de_nome(titulo in "(?s).{0,120}") {
            let s = slug(&titulo);
            prop_assert!(nome_valido(&s), "{s:?}");
            prop_assert_eq!(slug(&s), s);
        }

        #[test]
        fn leitura_nao_quebra_com_lixo(arquivo in "(?s)(---\n)?.{0,200}") {
            let _ = ler(&arquivo);
        }
    }
}
