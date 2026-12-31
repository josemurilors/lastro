//! Seções Markdown em ordem de origem, com os cabeçalhos no próprio texto.

/// Uma seção com os espaços, as quebras de linha e o cabeçalho originais.
#[derive(Debug)]
pub struct Secao<'a> {
    pub titulo: &'a str,
    pub texto: &'a str,
}

/// Corta antes dos cabeçalhos ATX fora de cercas de código Markdown.
pub fn cortar(texto: &str) -> Vec<Secao<'_>> {
    let mut secoes = Vec::new();
    let (mut inicio, mut posicao, mut titulo) = (0, 0, "");
    let mut cerca = None;
    for linha in texto.split_inclusive('\n') {
        let margem = linha.trim_start_matches(' ');
        if linha.len() - margem.len() <= 3 {
            let sinal = margem.as_bytes().first().copied().unwrap_or_default();
            let largura = margem.bytes().take_while(|&b| b == sinal).count();
            match cerca {
                Some((s, n))
                    if s == sinal && largura >= n && margem[largura..].trim().is_empty() =>
                {
                    cerca = None;
                }
                None if matches!(sinal, b'\x60' | b'~')
                    && largura >= 3
                    && (sinal != b'\x60' || !margem[largura..].contains('\x60')) =>
                {
                    cerca = Some((sinal, largura));
                }
                None if sinal == b'#'
                    && largura <= 6
                    && (margem[largura..].is_empty()
                        || margem[largura..].starts_with([' ', '\t', '\r', '\n'])) =>
                {
                    if inicio < posicao {
                        secoes.push(Secao {
                            titulo,
                            texto: &texto[inicio..posicao],
                        });
                    }
                    inicio = posicao;
                    let nome = margem[largura..].trim();
                    let sem_fecho = nome.trim_end_matches('#');
                    titulo = if sem_fecho.ends_with([' ', '\t']) || sem_fecho.is_empty() {
                        sem_fecho.trim_end()
                    } else {
                        nome
                    };
                }
                _ => {}
            }
        }
        posicao += linha.len();
    }
    secoes.push(Secao {
        titulo,
        texto: &texto[inicio..],
    });
    secoes
}

/// Fatia em até limite bytes, preferindo finais de linha e, sem eles, espaços. Exige limite de pelo menos quatro bytes.
pub fn partes(mut texto: &str, limite: usize) -> impl Iterator<Item = &str> {
    assert!(limite >= 4);
    std::iter::from_fn(move || {
        if texto.is_empty() {
            return None;
        }
        let prefixo = &texto[..texto.floor_char_boundary(limite)];
        let fim = if prefixo.len() < texto.len() {
            prefixo
                .rfind('\n')
                .or_else(|| prefixo.rfind(' '))
                .map_or(prefixo.len(), |i| i + 1)
        } else {
            prefixo.len()
        };
        let (parte, resto) = texto.split_at(fim);
        texto = resto;
        Some(parte)
    })
}

#[cfg(test)]
mod testes {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn cercas_respeitam_tipo_largura_e_fecho() {
        let texto = "prefácio\r\n   ~~~~md\n## código\n\x60\x60\x60\n~~~\n# ainda código\n~~~~\n## Seção ###\n\x60\x60\x60\n# cerca aberta";
        let secoes = cortar(texto);
        assert_eq!(secoes.len(), 2);
        assert_eq!(secoes[1].titulo, "Seção");
        assert!(secoes[0].texto.contains("# ainda código"));
        assert!(secoes[1].texto.ends_with("# cerca aberta"));
    }

    proptest! {
        #[test]
        fn reconstroi_texto_sem_quebrar_utf8(
            linhas in prop::collection::vec(
                prop_oneof![
                    any::<String>(),
                    Just("## seção\r\n".into()),
                    Just("\x60\x60\x60md\n# código\n\x60\x60\x60\n".into()),
                    Just("~~~~\n# código\n~~~~\n".into()),
                ], 0..30
            ),
            limite in 4..80usize,
        ) {
            let texto = linhas.concat();
            let secoes = cortar(&texto);
            prop_assert_eq!(secoes.iter().map(|s| s.texto).collect::<String>(), texto.as_str());
            for secao in secoes {
                let partes: Vec<_> = partes(secao.texto, limite).collect();
                prop_assert!(partes.iter().all(|p| !p.is_empty() && p.len() <= limite));
                prop_assert_eq!(partes.concat(), secao.texto);
            }
        }
    }
}
