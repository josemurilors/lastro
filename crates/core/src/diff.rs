//! Diff em dois níveis: blocos de linhas e, dentro do bloco alterado, palavras.

use std::time::{Duration, Instant};

use serde::Serialize;
use similar::{ChangeTag, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Igual,
    Removido,
    Inserido,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Trecho {
    pub op: Op,
    pub texto: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Bloco {
    pub mudou: bool,
    pub trechos: Vec<Trecho>,
}

#[derive(Debug, Serialize)]
pub struct Diff {
    pub blocos: Vec<Bloco>,
    pub linhas_mais: i32,
    pub linhas_menos: i32,
}

/// Compara dois textos. Juntar os trechos sem os `Inserido` devolve `antes`; sem os `Removido`, `depois`.
pub fn comparar(antes: &str, depois: &str) -> Diff {
    comparar_ate(antes, depois, Instant::now() + Duration::from_millis(250))
}

fn comparar_ate(antes: &str, depois: &str, prazo: Instant) -> Diff {
    let mut d = Diff {
        blocos: Vec::new(),
        linhas_mais: 0,
        linhas_menos: 0,
    };
    let (mut igual, mut velho, mut novo) = (String::new(), String::new(), String::new());
    for c in TextDiff::configure()
        .deadline(prazo)
        .diff_lines(antes, depois)
        .iter_all_changes()
    {
        match c.tag() {
            ChangeTag::Equal => {
                fechar_mudanca(&mut d, &mut velho, &mut novo, prazo);
                igual.push_str(c.value());
            }
            ChangeTag::Delete => {
                fechar_igual(&mut d, &mut igual);
                velho.push_str(c.value());
                d.linhas_menos += 1;
            }
            ChangeTag::Insert => {
                fechar_igual(&mut d, &mut igual);
                novo.push_str(c.value());
                d.linhas_mais += 1;
            }
        }
    }
    fechar_igual(&mut d, &mut igual);
    fechar_mudanca(&mut d, &mut velho, &mut novo, prazo);
    d
}

fn fechar_igual(d: &mut Diff, texto: &mut String) {
    if !texto.is_empty() {
        let trecho = Trecho {
            op: Op::Igual,
            texto: std::mem::take(texto),
        };
        d.blocos.push(Bloco {
            mudou: false,
            trechos: vec![trecho],
        });
    }
}

fn fechar_mudanca(d: &mut Diff, velho: &mut String, novo: &mut String, prazo: Instant) {
    if velho.is_empty() && novo.is_empty() {
        return;
    }
    let mut trechos: Vec<Trecho> = Vec::new();
    for c in TextDiff::configure()
        .deadline(prazo)
        .diff_words(velho.as_str(), novo.as_str())
        .iter_all_changes()
    {
        let op = match c.tag() {
            ChangeTag::Equal => Op::Igual,
            ChangeTag::Delete => Op::Removido,
            ChangeTag::Insert => Op::Inserido,
        };
        match trechos.last_mut() {
            Some(t) if t.op == op => t.texto.push_str(c.value()),
            _ => trechos.push(Trecho {
                op,
                texto: c.value().to_string(),
            }),
        }
    }
    d.blocos.push(Bloco {
        mudou: true,
        trechos,
    });
    velho.clear();
    novo.clear();
}

#[cfg(test)]
mod testes {
    use proptest::prelude::*;

    use super::*;

    fn lado(d: &Diff, fora: Op) -> String {
        d.blocos
            .iter()
            .flat_map(|b| &b.trechos)
            .filter(|t| t.op != fora)
            .map(|t| t.texto.as_str())
            .collect()
    }

    #[test]
    fn troca_de_uma_palavra_aparece_no_nivel_de_palavra() {
        let d = comparar("a\nporta 80 aberta\nz\n", "a\nporta 443 aberta\nz\n");
        assert_eq!((d.linhas_mais, d.linhas_menos), (1, 1));
        let mudado: Vec<_> = d.blocos.iter().filter(|b| b.mudou).collect();
        assert_eq!(mudado.len(), 1);
        let palavras: Vec<_> = mudado[0]
            .trechos
            .iter()
            .filter(|t| t.op != Op::Igual)
            .map(|t| (t.op, t.texto.as_str()))
            .collect();
        assert_eq!(palavras, [(Op::Removido, "80"), (Op::Inserido, "443")]);
    }

    #[test]
    fn prazo_esgotado_preserva_os_dois_textos() {
        let antes = "a\nlinha comum\nb\n";
        let depois = "x\nlinha comum\ny\n";
        let expirado = Instant::now() - Duration::from_secs(1);
        let diff = comparar_ate(antes, depois, expirado);
        assert_eq!(lado(&diff, Op::Inserido), antes);
        assert_eq!(lado(&diff, Op::Removido), depois);
        assert_eq!((diff.linhas_mais, diff.linhas_menos), (3, 3));
        let palavras = comparar_ate("a comum b", "x comum y", expirado);
        assert!(palavras.blocos[0].trechos.iter().all(|t| t.op != Op::Igual));
    }

    proptest! {
        #[test]
        fn aplicar_o_diff_reconstroi_os_dois_textos(a in "[ab \n\r\té.:]{0,60}", b in "[ab \n\r\té.:]{0,60}") {
            let d = comparar(&a, &b);
            prop_assert_eq!(lado(&d, Op::Inserido), a.clone());
            prop_assert_eq!(lado(&d, Op::Removido), b.clone());
            prop_assert_eq!(a == b, d.blocos.iter().all(|x| !x.mudou));
        }
    }
}
