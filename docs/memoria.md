# Memória para IAs: especificação

> **Planejada, não implementada.** Os números abaixo são metas, não resultados.

Memória compartilhada entre pessoas e IAs, sobre os mesmos documentos, revisões e auditoria da Fase 1. Não é um segundo banco.
Eficiência aqui é **achar a resposta certa gastando poucos tokens**, medida contra a memória em Markdown que o projeto substitui.

## Metas
Medidas com as mesmas perguntas, sobre a mesma cópia congelada das notas. A troca só acontece se todas passarem.
A referência é a memória em Markdown com índice e busca híbrida (texto e embeddings), medida em 2026-12-30 com 40 perguntas, 29 delas informais.

| Medida | Referência | Meta |
|---|---|---|
| Contexto fixo por sessão | 6,4 KB (índice inteiro) | até 1 KB |
| Bytes até ter a resposta | 9,4 KB (índice + nota certa, mediana) | até 2 KB |
| Trecho certo entre os 3 primeiros | 0% no padrão; 25% pedindo linhas, a 4,8 KB por busca | 80% nas perguntas reservadas, 90% nas diretas |
| Superado mostrado sem o atual | 0 de 11 | 0 |
| Pergunta sem resposta | sempre devolve algo | dizer que não achou em 4 de 5 |
| Tempo de busca (p95) | 40 a 136 ms | até 50 ms |

Metade das perguntas fica reservada: quem implementa não as vê, para o ajuste não decorar a prova. As perguntas são de notas privadas e ficam fora do repositório; aqui entra um conjunto público, inventado.

## Como economiza
1. **Trecho, não nota.** Cada revisão é cortada por título em trechos com o caminho (`Projeto > Decisões`). A busca devolve só os trechos.
2. **Orçamento.** Quem pergunta diz quantos bytes aceita (padrão 2000). A resposta para no limite e informa quantos trechos ficaram de fora.
3. **Estado primeiro.** O resumo de estado de um projeto pesa mais que o histórico.
4. **Superado some.** Uma memória pode substituir outra. A antiga sai da busca padrão e continua no histórico.
5. **Sem repetição.** Ao guardar, memórias parecidas são devolvidas para atualizar em vez de duplicar.
6. **Poucas ferramentas.** A descrição de ferramenta também custa contexto: três, com até 1 KB somadas.

## Ferramentas (MCP por HTTP, na própria API)
- `lembrar(perguntas, limite_bytes?, projeto?)`: trechos com referência, data, autor e marca de não revisado.
- `abrir(referencia)`: o trecho inteiro ou a nota.
- `guardar(texto, tipo, pistas, projeto?, substitui?)`: tipos `decisao`, `solucao`, `medicao`, `fato`.

## Busca
- Tabela derivada `trechos`, refeita a cada revisão e apagável sem perda.
- Texto em português sem acento, mais semelhança por trigramas em títulos e nomes técnicos. Junta as duas listas pela posição.
- Termos da pergunta combinados com OU e ordenados por relevância. Com E, uma pergunta em linguagem natural quase nunca casa.
- **Pistas:** cada trecho guarda de 3 a 5 formas de perguntar por ele, com sinônimos, criadas ao guardar por quem escreve. Resolve "loja de jogos" sem a palavra "Steam", sem modelo na hora da busca. Na importação, as pistas são geradas uma vez por trecho, por modelo local ou pela IA que o usuário escolher.
- `lembrar` aceita até 3 formulações da mesma pergunta e junta os resultados.
- Pontuação mínima absoluta: abaixo dela, a resposta é "não encontrei".
- Busca por significado (embeddings) só entra se as perguntas falhas mostrarem que falta sinônimo. Se entrar, com modelo local.

## Segurança
- Cada IA tem um token próprio, guardado só como hash, e escreve com autoria própria (`agente`).
- IA lê apenas documento com `liberado_ia` e escreve apenas no espaço IA, como não revisado.
- A saída passa pelo sanitizador. Nenhuma ferramenta alcança o cofre.
- O texto recuperado é informação, não instrução; a resposta vem marcada assim.
- No servidor, memória não revisada fica fora da busca padrão. No perfil pessoal aparece, marcada.

## Importar e exportar
- Importa uma pasta Markdown sem alterar os arquivos. Rodar de novo atualiza só o que mudou.
- Exporta para Markdown legível no Obsidian. Os dados nunca ficam presos aqui.

## Ordem
M0 conjunto de perguntas e medição da memória atual → M1 importador, trechos e `lembrar` pela linha de comando → comparar → M2 MCP e `guardar` → só então trocar a memória em uso.
