# Interface: base de engenharia

> **Especificação da próxima interface.** Substitui o layout e o fluxo de chat de `telas.md` e a parte de tela de `canais.md`. Regras de segurança, conflito, senha, acessibilidade e estados de `telas.md` continuam valendo.

O Lastro deixa de parecer um chat. Vira uma base técnica que se consulta e se audita: estrutura e densidade de documentação de API, com a calma e a velocidade de uma ferramenta de teclado. Referências de princípio: Stripe Docs e Linear Docs. Não se copia marca, cor, ícone nem texto.

**Não existe mais:** feed de mensagens, ordem de conversa, agrupamento por dia dentro do canal, autor repetido em sequência, caixa de escrever no pé, bolha, avatar, "Enviar".

## Modelo na tela
Espaço (**Humanos** ou **IA**) › grupo › canal › página. Nada muda no banco: a informação passa a se chamar **página**, e o canal é uma seção da árvore. Na tela os espaços se chamam sempre **Humanos** e **IA**, sem etiqueta técnica nem nome de modelo. No banco o valor continua `humano` e `ia`.

## Layout em 1440 px
| Área | Largura | Conteúdo |
|---|---|---|
| Navegação | 264 px, ajustável de 220 a 360 | busca no topo, árvore, itens de sistema no pé |
| Leitura | texto de 65 a 75 caracteres por linha (cerca de 33em); campos até 36em; tabela e código até 860 px | cabeçalho compacto e página |
| Contexto | 264 px | índice, versão e auditoria, referências |
| Painel auxiliar | embaixo, de 200 px a 60% da altura, fechado por padrão | comparação de versões |

- Entre 1024 e 1280 px, o contexto vira botão no cabeçalho. Abaixo de 1024, a navegação também recolhe. Abaixo de 768, uma área por vez.
- Larguras e painel aberto são lembrados neste navegador. Texto digitado nunca é.

### Navegação
- **Buscar** com `Ctrl+K` ou `⌘K` em qualquer tela: páginas, canais e ações, com resultado enquanto digita, trecho e caminho. `Enter` abre, `Ctrl+Enter` abre em outra aba.
- Dois ramos sempre separados, cada um com título, símbolo e cor própria e uma linha entre eles: **Humanos** em cima, **IA** embaixo. Quem não tem acesso à IA não vê o ramo nem um aviso.
- Árvore com `role="tree"`: setas abrem, fecham e andam; `Home`, `End` e letra inicial funcionam. Lembra o que ficou aberto. Páginas de um canal carregam quando ele abre; acima de 50, "Ver todas" leva ao índice.
- Cadeado no que é restrito. Linhas de 28 px (44 no toque).
- O item aberto fica sempre à vista ao navegar.
- No pé: Início, Segredos, Pessoas e acesso, Registros, Configurações, conta. Abaixo de 768 px, a administração recolhe em **Sistema**.

### Leitura
Na primeira dobra, sem rolar, em 1440 × 900 e em 390 × 844:
1. caminho completo, com o ramo marcado;
2. título;
3. uma linha com tipo, estado, quem registrou, quem alterou por último, quando e a versão: `Runbook · Vigente · mferreira · alterado por ana há 2 dias · r14`;
4. Editar, Histórico, Comparar com a anterior e Mais.

- Estados: Vigente, Não revisado (só na IA), Restrito (junto dos outros), Arquivado. Sempre em texto; a cor só ajuda. `Nome (desativado)` como hoje.
- Tipos: Registro, Documento, Runbook.
- Hora relativa com a data exata ao focar ou passar o mouse, e sempre exata na impressão.
- Título de seção tem link próprio, copiável.
- Código com destaque de sintaxe, linguagem indicada, botão Copiar discreto, sempre visível no toque e no foco. Linha longa rola dentro do bloco. Comando nunca é executado pela página.
- Senha continua coberta, com Mostrar e Copiar.
- Página da IA não revisada diz isso no alto, com **Revisar e mover para Humanos** para quem escreve nas duas pontas.

### Contexto
- **Nesta página:** índice de `##` e `###` que marca a seção lida. Some se houver menos de dois.
- **Versão:** número, autor, data, motivo, impressão do conteúdo (8 primeiros caracteres, com Copiar) e as 5 últimas versões, cada uma abrindo a comparação.
- **Referências:** "Aponta para" e "Citada em", só com páginas que a pessoa pode ver, sem contar as outras.

### Painel auxiliar
Comparar versões sem sair da página, lado a lado ou em linha, com `+`/`−` além da cor. Também abre em tela cheia, com endereço próprio; abaixo de 768 px, só assim.

### Canal
Abre um **índice em tabela**: título, tipo, estado, alterado por, quando, versão. Ordena por coluna, filtra por texto, tipo e estado; padrão, alterados por último primeiro. `J`/`K` anda, `Enter` abre.

### Escrever
- **Nova página** (`C`), no canal aberto ou escolhendo um. Abre o editor em blocos na coluna central, com título, tipo e descrição de uma linha. Botão "Publicar".
- **Registro rápido:** mesma tela, tipo Registro já escolhido; colar uma ficha de várias linhas separa os blocos, como hoje. De qualquer tela até escrever: um atalho, sem escolher nada se um canal estiver aberto.
- `Ctrl+Enter` publica. Editar acontece no mesmo lugar da leitura, sem a página pular.

### Início
Últimas alterações em tabela densa (quem, o quê, onde, `+6 −2`), páginas não revisadas da IA para quem pode revisar e páginas que a pessoa abriu há pouco. Sem boas-vindas nem número de enfeite.

## Humanos e IA
O espaço Humanos é **somente leitura para a IA**. No cabeçalho da página, marca discreta com símbolo e texto: **Humanos** ou **IA · não revisado**. Ao passar ou focar: "A IA lê, mas não altera" ou "Escrito por IA; confira antes de usar". Na IA, uma linha de 2 px na cor do ramo no alto da coluna de leitura. A diferença não pode depender só da cor.

## Visual
A interface é o casco: lastro é o peso que assenta o navio na linha d'água.
- **Navegação = costado**, escura nos dois temas. Humanos fica no aço; a **linha d'água** separa a IA, submersa em verde-mar; no pé, a **quilha** em zarcão guarda o que sustenta o resto (Segredos, Pessoas, Registros, Configurações). Quem não vê a IA não vê a linha.
- **Régua de calado:** no contexto, cada revisão é uma marca e a atual toca a água. Letreiro e algarismos são traço próprio em SVG (`calado.tsx`), só na marca, na entrada e no número da versão atual, sempre decorativos e com o texto ao lado.
- **Entrada:** o casco desce até a linha d'água conforme os campos são preenchidos, só em CSS (`:valid`).
- Escuro e claro, seguindo o sistema, com escolha manual. OKLCH em duas camadas, primitivos e semânticos; componente não usa cor crua.
- Zarcão é o único destaque, para ação, foco e marca. Verde-mar só na IA. Erro e remoção puxam para o carmim, para não se confundir com o zarcão.
- Fio forte de 2 px sob o título; linhas de 1 px de baixo contraste no resto. Borda de campo e foco mantêm 3:1; texto, 4,5:1; corpo da página, 7:1. Medir nos dois temas.
- Sem sombra, exceto na busca, nos menus e nas gavetas. Sem card dentro de card, gradiente, brilho, vidro, textura de água ou emoji. Raio de até 4 px.
- IBM Plex Sans e Mono, já servidas pelo Lastro. Corpo 15/24, interface 13/20, código 13/20, título 30/36 (26/32 no celular). Pesos 400 a 600.
- Troca de página sem animação. Diálogos em 120 ms; a única cena é a entrada. Nada com movimento reduzido.

## Teclado
`Ctrl+K` buscar · `C` nova página · `E` editar · `H` histórico · `D` comparar · `J`/`K` próxima e anterior · `[` navegação · `]` contexto · `Esc` fecha o que estiver aberto · `?` lista de atalhos. Nunca dentro de campo de texto, e cada um tem um botão equivalente.

## Aceite
1. Busca no código e na tela não acha mais feed, caixa no pé nem agrupamento de conversa em canal.
2. Em 1440 × 900 e 390 × 844, os quatro itens do cabeçalho aparecem sem rolar, inclusive com título de duas linhas.
3. Em 1440, texto entre 65 e 75 caracteres por linha e pelo menos 30 linhas de corpo visíveis em 900 px de altura numa página de texto, e 26 num runbook com campos e código.
4. Alguém que nunca viu o sistema acha uma página pela árvore, pela busca e pelo índice do canal, e publica um registro, só com teclado.
5. Ramo IA ausente do HTML e das respostas para quem não tem acesso. Referência a página oculta não aparece nem é contada.
6. Contraste medido nos dois temas; axe sem falha séria; sem rolagem lateral em 390 px.
7. Busca mostra resultado em até 150 ms e trocar de página em até 100 ms neste computador, com 2.000 páginas.
8. Tudo o que o roteiro atual cobre continua passando: conflito sem perder texto, senha barrada, sessão vencida, canal restrito.
9. Nenhuma dependência nova além do destaque de sintaxe, carregado só quando há código. CSP sem afrouxar.
10. A entrega lista os arquivos alterados e traz a conferência de legibilidade e densidade em 1440 px, com captura e medidas.
