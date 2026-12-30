//! `[[Alvo]]`, `[[Alvo|apelido]]` e `[[Alvo#seção]]`.

/// Alvos citados no texto, sem repetição (ignorando caixa), na ordem em que aparecem.
// shortcut: conta links dentro de bloco de código também; filtrar quando houver parser de Markdown.
pub fn alvos(texto: &str) -> Vec<String> {
    let mut vistos = std::collections::HashSet::new();
    texto
        .split("[[")
        .skip(1)
        .filter_map(|resto| resto.split_once("]]"))
        .filter(|(dentro, _)| !dentro.contains('\n'))
        .map(|(dentro, _)| {
            dentro
                .split(['|', '#'])
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|alvo| !alvo.is_empty() && vistos.insert(alvo.to_lowercase()))
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn extrai_alvos_sem_apelido_nem_secao_e_sem_repetir() {
        let t = "[[Rede]] e [[ VPN | a vpn ]], [[Rede#Portas]], [[rede]], [[]], [[a\nb]] [x]";
        assert_eq!(alvos(t), ["Rede", "VPN"]);
    }
}
