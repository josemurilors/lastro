# Eliminar dados pessoais: especificação

> **Direção aprovada em 2026-12-31; os detalhes abaixo aguardam aprovação. Nada daqui está implementado.** Não é parecer jurídico.

Atender a um pedido de eliminação sem quebrar o histórico nem a auditoria. Substitui a regra "usuário nunca é apagado, só desativado": a **linha** continua, os dados da pessoa saem.

## Anonimizar uma pessoa
- Só para conta já desativada, por administrador, com a própria senha e motivo. Não vale para a própria conta, a de emergência nem IA.
- Nome vira `Pessoa removida nº <id>`; login vira um marcador único; identificador e grupos do AD, hash da senha e vínculos com equipes e acessos saem. Tokens e sessões são revogados.
- O `id` fica, então autoria, revisões e cadeia da auditoria continuam conferindo.
- A sincronização do AD não pode recriar os dados na mesma linha. Se a pessoa voltar, ganha conta nova.
- O nome escrito **dentro** de páginas não é procurado nem trocado sozinho. A tela avisa e oferece a busca.

## Apagar uma página de vez
- Só página arquivada, por administrador, com a própria senha e motivo.
- Título, texto e resumo de **todas** as revisões, inclusive a atual, viram `[expurgado]`. Saem também descrição, termos de busca, vetores, fontes e imagens da página.
- A página some de listas, busca, memória e links; o endereço responde como inexistente. Fica o registro de quem apagou, quando e por quê.
- Reaproveita `expurgar_revisoes()`, que hoje recusa a revisão atual e só roda como dono do banco. `verificar_revisoes()` continua sem acusar nada.
- O motivo fica na auditoria para sempre: a tela pede para não escrever dado pessoal nele.

## Auditoria
- Eventos novos deixam de gravar o login em `detalhes`; o `id` basta. Hoje gravam `permissoes.rs` e `identidade.rs`.
- Eventos antigos com login **não são reescritos**: isso quebraria a cadeia. É um limite declarado, até haver prazo de descarte.
- Prazo de guarda e descarte da auditoria ficam para outra entrega: dependem do prazo que o responsável pela instalação definir.

## Cópias de segurança
- As cópias guardam o que foi apagado por até 12 meses, e restaurar traz tudo de volta.
- Cada eliminação grava só tipo, id e data numa lista, levada junto de cada cópia nova e mantida também fora dela.
- `infra/copia.sh restaurar` reaplica a lista antes de abrir o Lastro. Sem a lista mais nova, avisa e pede confirmação.

## Fora desta entrega
Exportar os dados de uma pessoa, aviso de privacidade, esconder a lista de contas de quem não administra, prazo da auditoria.

## Ordem
1. Anonimizar pessoa e tirar o login dos eventos novos.
2. Apagar página de vez.
3. Lista de eliminações na cópia e na restauração.
4. Auditoria de segurança; ajustar README e [segurança](seguranca.md).

## Aceite
1. Depois de anonimizar, nome, login e identificador do AD não aparecem em nenhuma tabela, exceto em eventos antigos da auditoria e em texto de página, e a tela diz isso.
2. `verificar_auditoria()` e `verificar_revisoes()` não acusam nada depois das duas operações.
3. Página apagada: o texto não aparece no banco, na busca, na memória, nas imagens nem na exportação.
4. Restaurar uma cópia anterior não traz de volta o que foi eliminado.
5. Token, IA e quem não é administrador recebem recusa; a pessoa anonimizada não entra.
6. Sincronizar com o AD não devolve o nome.
