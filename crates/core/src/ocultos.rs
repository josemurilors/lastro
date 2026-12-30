//! `||valor||` escrito no texto: o que vai para o cofre antes de o texto ser salvo.

/// Um `||valor||`. `inicio..fim` é o intervalo em bytes, barras inclusive.
#[derive(Debug, PartialEq)]
pub struct Oculto {
    pub inicio: usize,
    pub fim: usize,
    pub valor: String,
    /// Texto da mesma linha antes das barras (`Senha`, `PIN`); pode ser vazio.
    pub nome: String,
}

/// `||` grudado em texto e sem par: salvar assim deixaria uma senha em claro.
#[derive(Debug, PartialEq)]
pub struct SemPar;

/// Acha os `||valor||` de cada linha. Blocos de código cercados são literais.
pub fn achar(texto: &str) -> Result<Vec<Oculto>, SemPar> {
    let mut achados = Vec::new();
    let mut cerca: Option<char> = None;
    let mut base = 0;
    for linha in texto.split_inclusive('\n') {
        let inicio_linha = base;
        base += linha.len();
        let dentro = linha.trim_start();
        if let Some(c) = ['`', '~']
            .into_iter()
            .find(|c| dentro.starts_with(&c.to_string().repeat(3)))
        {
            match cerca {
                Some(aberta) if aberta == c => cerca = None,
                None => cerca = Some(c),
                _ => {}
            }
            continue;
        }
        if cerca.is_none() {
            da_linha(
                linha.trim_end_matches(['\n', '\r']),
                inicio_linha,
                &mut achados,
            )?;
        }
    }
    Ok(achados)
}

fn da_linha(linha: &str, base: usize, achados: &mut Vec<Oculto>) -> Result<(), SemPar> {
    let barras: Vec<usize> = linha.match_indices("||").map(|(i, _)| i).collect();
    let mut i = 0;
    let mut depois_do_anterior = 0;
    while i < barras.len() {
        let a = barras[i];
        let par = barras.get(i + 1).copied();
        let valor = par.map(|b| linha[a + 2..b].trim());
        // Entre crases, `a || b` é o operador: só conta como senha se vier grudado.
        let no_codigo = linha[..a].matches('`').count() % 2 == 1;
        match (par, valor) {
            (Some(b), Some(v)) if !v.is_empty() && !(no_codigo && v != &linha[a + 2..b]) => {
                achados.push(Oculto {
                    inicio: base + a,
                    fim: base + b + 2,
                    valor: v.to_string(),
                    nome: nome(&linha[depois_do_anterior..a]),
                });
                depois_do_anterior = b + 2;
                i += 2;
            }
            _ => {
                let grudado = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && c != '|');
                if !no_codigo
                    && (grudado(linha[..a].chars().last())
                        != grudado(linha[a + 2..].chars().next()))
                {
                    return Err(SemPar);
                }
                i += 1;
            }
        }
    }
    Ok(())
}

fn nome(antes: &str) -> String {
    antes
        .trim_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .take(80)
        .collect()
}

#[cfg(test)]
mod testes {
    use proptest::prelude::*;

    use super::*;

    fn valores(t: &str) -> Vec<(String, String)> {
        achar(t)
            .unwrap()
            .into_iter()
            .map(|o| (o.nome, o.valor))
            .collect()
    }

    fn par(n: &str, v: &str) -> (String, String) {
        (n.into(), v.into())
    }

    #[test]
    fn acha_valor_e_nome_na_linha() {
        assert_eq!(
            valores("Login: ana\nSenha: ||Ab:12=xy||\n- **PIN**: || 4321 || e PUK ||99||"),
            [
                par("Senha", "Ab:12=xy"),
                par("PIN", "4321"),
                par("e PUK", "99")
            ]
        );
        assert_eq!(valores("||so||"), [par("", "so")]);
    }

    #[test]
    fn codigo_cercado_e_operadores_nao_sao_senha() {
        assert!(valores("```sh\ntrue || false || echo\n```\n~~~\n||x||\n~~~").is_empty());
        assert!(valores("use a || b no script\ntabela | a || |\nvazio ||||").is_empty());
        assert!(valores("`a || b`").is_empty());
    }

    #[test]
    fn barra_sem_par_e_recusada() {
        for t in ["Senha: ||abc", "abc||", "||duas\nlinhas||", "||a|| e ||b"] {
            assert_eq!(achar(t), Err(SemPar), "{t:?}");
        }
    }

    proptest! {
        #[test]
        fn depois_de_trocar_o_valor_nao_sobra(
            antes in "[a-z :\n]{0,20}", valor in "[A-Z0-9:=.]{1,12}", depois in "[a-z .\n]{0,20}"
        ) {
            let t = format!("{antes}||{valor}||{depois}");
            let achados = achar(&t).unwrap();
            prop_assert_eq!(achados.len(), 1);
            let o = &achados[0];
            prop_assert_eq!(&o.valor, &valor);
            prop_assert_eq!(&t[o.inicio..o.fim], format!("||{valor}||"));
        }
    }
}
