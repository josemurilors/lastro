//! Barra senhas cadastradas em texto livre sem guardar a senha: compara impressões HMAC.

use std::collections::HashSet;

use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::percent_decode_str;
use sha2::Sha256;

/// Senha mais curta que isto não gera impressão.
pub const MINIMO: usize = 8;
/// O que sobra ao aparar a pontuação precisa disto, senão o filtro barraria palavras soltas.
const MINIMO_APARADO: usize = 4;
/// Senha partida em mais pedaços que isto não cabe na janela de busca.
const JANELA: usize = 8;

/// Faixas em bytes dos pedaços alfanuméricos; todo o resto é separador.
fn pedacos(texto: &str) -> Vec<(usize, usize)> {
    let mut saida = Vec::new();
    let mut inicio = None;
    for (i, c) in texto.char_indices() {
        match (c.is_alphanumeric(), inicio) {
            (true, None) => inicio = Some(i),
            (false, Some(a)) => {
                saida.push((a, i));
                inicio = None;
            }
            _ => {}
        }
    }
    saida.extend(inicio.map(|a| (a, texto.len())));
    saida
}

fn hmac(chave: &[u8], trecho: &str) -> Vec<u8> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(chave).expect("HMAC aceita chave de qualquer tamanho");
    mac.update(trecho.to_lowercase().as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// HMAC em hexadecimal, para um código que ninguém de fora possa calcular nem adivinhar.
pub fn assinar(chave: &[u8], texto: &str) -> String {
    // Subchave própria, e o texto como veio: nada aqui se confunde com uma impressão de senha.
    let mut mac = Hmac::<Sha256>::new_from_slice(&hmac(chave, "lastro-previa"))
        .expect("HMAC aceita chave de qualquer tamanho");
    mac.update(texto.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// O que se procura de uma senha, ou `None` se o filtro não consegue protegê-la.
fn alvo(senha: &str) -> Option<&str> {
    let aparada = senha.trim_matches(|c: char| !c.is_alphanumeric());
    let protegivel = senha.chars().count() >= MINIMO
        && aparada.chars().count() >= MINIMO_APARADO
        && pedacos(aparada).len() <= JANELA;
    protegivel.then_some(aparada)
}

/// Janelas de até 8 pedaços, no texto como veio e com os `%XX` de URL decodificados.
fn janelas(texto: &str, mut visitar: impl FnMut(&str)) {
    let decodificado = percent_decode_str(texto).decode_utf8_lossy();
    let mut textos = vec![texto];
    if decodificado != texto {
        textos.push(&decodificado);
    }
    for texto in textos {
        let p = pedacos(texto);
        for i in 0..p.len() {
            for &(_, fim) in p.iter().skip(i).take(JANELA) {
                visitar(&texto[p[i].0..fim]);
            }
        }
    }
}

/// Impressão de uma senha cadastrada, ou `None` se o filtro não consegue protegê-la: menos de
/// 8 caracteres, menos de 4 depois de aparar a pontuação, ou mais de 8 pedaços.
pub fn impressao(chave: &[u8], senha: &str) -> Option<Vec<u8>> {
    alvo(senha).map(|a| hmac(chave, a))
}

/// Impressões de todos os trechos do texto que poderiam ser uma senha cadastrada.
pub fn candidatas(chave: &[u8], texto: &str) -> Vec<Vec<u8>> {
    let mut vistas = HashSet::new();
    janelas(texto, |janela| {
        vistas.insert(hmac(chave, janela));
    });
    vistas.into_iter().collect()
}

/// Procura no texto uma das impressões de senha já cadastradas.
pub fn tem_impressao(chave: &[u8], texto: &str, impressoes: &HashSet<Vec<u8>>) -> bool {
    let mut achou = false;
    janelas(texto, |janela| {
        achou = achou || impressoes.contains(&hmac(chave, janela));
    });
    achou
}

/// A senha está no texto, pelos mesmos critérios do filtro? Para quem tem a senha em mãos.
pub fn aparece(senha: &str, texto: &str) -> bool {
    let Some(alvo) = alvo(senha).map(str::to_lowercase) else {
        return false;
    };
    let mut achou = false;
    janelas(texto, |janela| {
        achou = achou || janela.to_lowercase() == alvo
    });
    achou
}

#[cfg(test)]
mod testes {
    use proptest::prelude::*;

    use super::*;

    const CHAVE: &[u8] = b"chave-de-teste-com-32-caracteres";

    fn barra(senha: &str, texto: &str) -> bool {
        let i = impressao(CHAVE, senha).expect("senha protegível");
        candidatas(CHAVE, texto).contains(&i)
    }

    #[test]
    fn acha_a_senha_em_varios_formatos() {
        let s = "Ab:12=xy";
        for texto in [
            "Ab:12=xy",
            "senha Ab:12=xy do switch",
            "\"Ab:12=xy\"",
            "'ab:12=XY'.",
            "https://admin:Ab:12=xy@host.exemplo/x",
            "https://host.exemplo/?p=Ab%3A12%3Dxy&q=1",
            "- AB:12=XY\n",
            "`Ab:12=xy`",
        ] {
            assert!(barra(s, texto), "{texto}");
        }
    }

    #[test]
    fn apara_as_pontas_e_aceita_frase() {
        assert!(barra("!Cavalo#2024!", "usar cavalo#2024 aqui"));
        assert!(barra(
            "correta bateria grampo",
            "a frase é Correta Bateria Grampo."
        ));
    }

    #[test]
    fn nao_barra_o_que_nao_e_a_senha() {
        assert!(!barra("Ab:12=xy", "Ab 12 xy e ab:12=x"));
    }

    #[test]
    fn senha_que_o_filtro_nao_protege_nao_gera_impressao() {
        assert_eq!(impressao(CHAVE, "Ab:12=x"), None); // 7 caracteres
        assert_eq!(impressao(CHAVE, "!!!!!!a!"), None); // sobraria "a"
        assert_eq!(impressao(CHAVE, "a.b.c.d.e.f.g.h.i"), None); // mais de 8 pedaços
    }

    #[test]
    fn aparece_so_em_fronteira_de_pedaco() {
        assert!(aparece("Ab:12=xy", "velha: AB:12=xy."));
        assert!(aparece("Ab:12=xy", "?p=Ab%3A12%3Dxy"));
        assert!(!aparece("Ab:12=xy", "Ab:12=xyz e zAb:12=xy"));
        assert!(
            !aparece("Ab:12=x", "Ab:12=x"),
            "senha que o filtro não protege"
        );
    }

    #[test]
    fn a_impressao_depende_da_chave() {
        assert_ne!(
            impressao(CHAVE, "Senha-Longa-1"),
            impressao(b"outra", "Senha-Longa-1")
        );
    }

    proptest! {
        #[test]
        fn aparece_concorda_com_o_filtro(senha in "[ab:!. ]{8,12}", texto in "[ab:!. %3AÉ]{0,40}") {
            let pelo_filtro = impressao(CHAVE, &senha).is_some_and(|i| candidatas(CHAVE, &texto).contains(&i));
            prop_assert_eq!(aparece(&senha, &texto), pelo_filtro);
        }

        #[test]
        fn toda_senha_protegida_e_achada_cercada_por_pontuacao(
            senha in "[A-Za-z0-9!@#:=._ -]{8,24}",
            antes in prop::sample::select(vec!["", "x ", "\"", "(", "senha: ", "u:p@ "]),
            depois in prop::sample::select(vec!["", " y", "\"", ")", ".\n", ", z"]),
        ) {
            if let Some(i) = impressao(CHAVE, &senha) {
                let texto = format!("{antes}{}{depois}", senha.to_uppercase());
                prop_assert!(candidatas(CHAVE, &texto).contains(&i), "{texto}");
            }
        }
    }
}
