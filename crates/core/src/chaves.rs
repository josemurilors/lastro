//! Chaves e tokens reconhecidos pelo formato, mesmo sem estarem cadastrados.

/// Prefixo, tamanho mínimo do que vem depois dele e maior sequência alfanumérica exigida ali.
/// shortcut: só emissores de prefixo próprio; senha sem formato continua com o sanitizador.
const PREFIXOS: &[(&str, usize, usize)] = &[
    ("lastro_", 40, 0),
    ("sk-", 20, 20), // OpenAI, OpenRouter
    ("sk-proj-", 40, 0),
    ("sk-ant-", 80, 0),
    ("sk_live_", 16, 16),
    ("rk_live_", 16, 16),
    ("ghp_", 36, 36),
    ("gho_", 36, 36),
    ("ghu_", 36, 36),
    ("ghs_", 36, 36),
    ("ghr_", 36, 36),
    ("github_pat_", 60, 20),
    ("glpat-", 20, 0),
    ("AIza", 35, 0),
    ("GOCSPX-", 28, 0),
    ("xoxb-", 20, 10),
    ("xoxp-", 20, 10),
    ("xapp-", 20, 10),
    ("hf_", 30, 30),
    ("npm_", 36, 36),
    ("hvs.", 24, 0),
    ("AGE-SECRET-KEY-1", 58, 58),
];
const PEM: [&str; 7] = ["", "RSA ", "EC ", "DSA ", "OPENSSH ", "ENCRYPTED ", "PGP "];
/// Quanto se lê depois de um prefixo: sem teto, `sk-sk-sk-…` custaria o quadrado do texto.
const TETO: usize = 512;
/// Basta para o maior mínimo de `PREFIXOS`.
const TETO_PREFIXO: usize = 96;

fn corpo(texto: &str, teto: usize) -> &str {
    let fim = texto
        .bytes()
        .take(teto)
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .count();
    &texto[..fim]
}

/// Exemplo como `ghp_xxxx` ou `glpat-seu-token-aqui` não conta.
fn sorteado(s: &str) -> bool {
    let tem = |f: fn(&u8) -> bool| s.as_bytes().iter().any(f);
    let mut distintos = s.as_bytes().to_vec();
    distintos.sort_unstable();
    distintos.dedup();
    distintos.len() >= 8
        && (tem(u8::is_ascii_digit) || tem(u8::is_ascii_lowercase) && tem(u8::is_ascii_uppercase))
}

fn maior_sequencia(s: &str, separador: impl Fn(char) -> bool) -> usize {
    s.split(separador).map(str::len).max().unwrap_or(0)
}

/// `antes` termina no meio de uma palavra? Escape (`\\n`) e `%XX` de URL não são palavra.
fn no_meio(antes: &str) -> bool {
    let b = antes.as_bytes();
    let escape = matches!(b, [.., b'\\', b'n' | b't' | b'r']);
    let url = matches!(b, [.., b'%', x, y] if x.is_ascii_hexdigit() && y.is_ascii_hexdigit());
    !escape && !url && antes.ends_with(char::is_alphanumeric)
}

/// Os corpos que seguem `prefixo` quando ele não está no meio de uma palavra, com o início dele.
fn depois_de<'a>(texto: &'a str, prefixo: &'a str) -> impl Iterator<Item = (usize, &'a str)> {
    texto
        .match_indices(prefixo)
        .filter(|&(i, _)| !no_meio(&texto[..i]))
        .map(|(i, p)| (i, &texto[i + p.len()..]))
}

fn aws(resto: &str) -> bool {
    let c = corpo(resto, TETO_PREFIXO);
    c.len() == 16
        && !c.ends_with("EXAMPLE") // o exemplo da documentação da AWS
        && c.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && c.bytes().collect::<std::collections::HashSet<_>>().len() >= 8
}

/// Token do OpenBao: `s.` é curto demais para valer sem o tamanho exato e os três tipos de letra.
fn openbao(resto: &str) -> bool {
    let c = corpo(resto, TETO_PREFIXO);
    c.len() == 24
        && c.bytes().all(|b| b.is_ascii_alphanumeric())
        && c.bytes().any(|b| b.is_ascii_digit())
        && c.bytes().any(|b| b.is_ascii_lowercase())
        && c.bytes().any(|b| b.is_ascii_uppercase())
}

fn jwt(resto: &str) -> bool {
    let cabecalho = corpo(resto, TETO);
    let Some(depois) = resto[cabecalho.len()..].strip_prefix(".eyJ") else {
        return false;
    };
    cabecalho.len() >= 10 && corpo(depois, TETO).len() >= 10
}

/// Só o cabeçalho, sem a chave embaixo, é documentação.
fn pem(resto: &str) -> bool {
    let janela = &resto.as_bytes()[..resto.len().min(TETO)];
    janela
        .split(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')))
        .any(|s| s.len() >= 40)
}

/// Posição, em bytes, de uma chave ou token de formato conhecido.
pub fn achar(texto: &str) -> Option<usize> {
    for &(prefixo, minimo, sequencia) in PREFIXOS {
        for (i, resto) in depois_de(texto, prefixo) {
            let c = corpo(resto, TETO_PREFIXO);
            if c.len() >= minimo
                && maior_sequencia(c, |c| matches!(c, '-' | '_')) >= sequencia
                && sorteado(c)
            {
                return Some(i);
            }
        }
    }
    for prefixo in ["AKIA", "ASIA"] {
        if let Some((i, _)) = depois_de(texto, prefixo).find(|(_, r)| aws(r)) {
            return Some(i);
        }
    }
    if let Some((i, _)) = depois_de(texto, "s.").find(|(_, r)| openbao(r)) {
        return Some(i);
    }
    if let Some((i, _)) = depois_de(texto, "eyJ").find(|(_, r)| jwt(r)) {
        return Some(i);
    }
    PEM.iter().find_map(|tipo| {
        let inicio = format!("-----BEGIN {tipo}PRIVATE KEY");
        texto
            .match_indices(&inicio)
            .find(|(i, p)| pem(&texto[i + p.len()..]))
            .map(|(i, _)| i)
    })
}

#[cfg(test)]
mod testes {
    use proptest::prelude::*;

    use super::*;

    // Montadas em partes: nenhuma chave, nem falsa, fica inteira no repositório.
    const ALEATORIO: &str = "a8Kd03LmQz7RtY2vWx5BnC1pHs9GfJ4eUi6oTqZ2sDfGh7JkLmN0bVcXzP3w";

    fn falsas() -> Vec<String> {
        let mut v: Vec<String> = PREFIXOS
            .iter()
            .map(|(p, minimo, _)| format!("{p}{}", &ALEATORIO.repeat(2)[..*minimo]))
            .collect();
        v.push(format!("s.{}", &ALEATORIO[..24]));
        v.push(format!("AKIA{}", "Q7ZX2MNB4KLP9RTW"));
        v.push(format!("eyJ{}.eyJ{}.x", &ALEATORIO[..20], &ALEATORIO[..30]));
        for tipo in PEM {
            v.push(format!("-----BEGIN {tipo}PRIVATE KEY-----\n{ALEATORIO}\n"));
        }
        v
    }

    #[test]
    fn acha_cada_formato_em_qualquer_lugar_do_texto() {
        for chave in falsas() {
            for (antes, depois) in [
                ("", ""),
                ("é a chave: ", " do servidor"),
                ("```sh\nexport X=\"", "\"\n```"),
                ("https://h/?k=", "&a=1"),
                ("{\"log\":\"linha\\n", "\"}"),
                ("https://h/?u=k%3D", ""),
            ] {
                let t = format!("{antes}{chave}{depois}");
                assert_eq!(achar(&t), Some(antes.len()), "{t}");
            }
        }
    }

    #[test]
    fn exemplo_e_texto_comum_passam() {
        for t in [
            "ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "OPENAI_API_KEY=sk-...",
            "sk-sua-chave-aqui-com-mais-de-20-letras",
            "glpat-seu-token-aqui-no-lugar",
            "AKIAXXXXXXXXXXXXXXXX",
            "AKIAIOSFODNN7EXAMPLE",
            "sk-ant-api03-sua-chave-aqui",
            "s.getElementsByClassName e s.trim()",
            "task-1234567890abcdefghijklmnop",
            "lastro_dono e lastro_app",
            "commit 794812f0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6",
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "O arquivo começa com -----BEGIN PRIVATE KEY----- e termina com -----END PRIVATE KEY-----",
            "{{secret:0a1b2c3d}}",
        ] {
            assert_eq!(achar(t), None, "{t}");
        }
        let cert = format!("-----BEGIN CERTIFICATE-----\n{ALEATORIO}\n");
        assert_eq!(achar(&cert), None);
    }

    #[test]
    fn texto_no_limite_nao_custa_o_quadrado() {
        let inicio = std::time::Instant::now();
        for p in ["sk-", "eyJ-", "glpat-", "-----BEGIN PRIVATE KEY"] {
            achar(&p.repeat(500_000 / p.len()));
        }
        assert!(inicio.elapsed().as_secs() < 10);
    }

    proptest! {
        #[test]
        fn nunca_quebra(t in "(?s)(sk-|eyJ|AKIA|-----BEGIN PRIVATE KEY|é|.){0,40}") {
            if let Some(i) = achar(&t) {
                prop_assert!(t.is_char_boundary(i));
            }
        }
    }
}
