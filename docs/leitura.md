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
| Leitura | texto de 68ch; tabela e código podem ir até 860 px | cabeçalho compacto e página |
| Contexto | 264 px | índice, versão e auditoria, referências |
| Painel auxiliar | embaixo, de 200 px a 60% da altura, fechado por padrão | comparação de versões |

- Entre 1024 e 1280 px, o contexto vira botão no cabeçalho. Abaixo de 1024, a navegação também recolhe. Abaixo de 768, uma área por vez.
- Larguras e painel aberto são lembrados neste navegador. Texto digitado nunca é.

### Navegação
- **Buscar** com `Ctrl+K` ou `⌘K` em qualquer tela: páginas, canais e ações, com resultado enquanto digita, trecho e caminho. `Enter` abre, `Ctrl+Enter` abre em outra aba.
- Dois ramos sempre separados, cada um com título, símbolo e cor própria e uma linha entre eles: **Humanos** em cima, **IA** embaixo. Quem não tem acesso à IA não vê o ramo nem um aviso.
- Árvore com `role="tree"`: setas abrem, fecham e andam; `Home`, `End` e letra inicial funcionam. Lembra o que ficou aberto. Páginas de um canal carregam quando ele abre; acima de 50, "Ver todas" leva ao índice.
- Cadeado no que é restrito. Linhas de 28 px (44 no toque).
- No pé: Novidades, Segredos, Pessoas e acesso, Registros, conta.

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

### Contexto
- **Nesta página:** índice de `##` e `###` que marca a seção lida. Some se houver menos de dois.
- **Versão:** número, autor, data, motivo, impressão do conteúdo (8 primeiros caracteres, com Copiar) e as 5 últimas versões, cada uma abrindo a comparação.
- **Referências:** "Aponta para" e "Citada em", só com páginas que a pessoa pode ver, sem contar as outras.

### Painel auxiliar
Primeiro uso real: comparar versões sem sair da página, lado a lado ou em linha, com `+`/`−` além da cor. Também abre em tela cheia, com endereço próprio.

O painel aceita abas. Hoje só existe **Comparar**; a aba **IA** aparece quando houver uma conexão configurada, nunca antes.

#### Aba IA (futura)
O Lastro não executa comando nem hospeda terminal. Ele se conecta a um **orquestrador de IAs** externo, que pode estar em outro servidor da rede, e mostra a conversa ali, ao lado da página.
- O orquestrador roda as IAs e os terminais, com endereço, login e permissões próprios. O Lastro guarda só o endereço e a identidade da conexão. Se ele cair, o Lastro continua inteiro.
- A IA lê e escreve no Lastro com token próprio e os limites de `identidade.md`. Senha guardada nunca vai na conversa.
- A pessoa escolhe enviar a página aberta; nada vai sozinho. O que a IA produzir entra no espaço IA, não revisado.
- Comando em servidor pede aprovação de uma pessoa a cada vez, e o pedido e a resposta ficam nos Registros.
- Só usa a aba quem tiver permissão para isso. O conteúdo do orquestrador fica em origem separada, sem acesso à sessão do Lastro.
- O protocolo se define quando o orquestrador tiver versão web.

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
- Escuro e claro, seguindo o sistema, com escolha manual. OKLCH em duas camadas, primitivos e semânticos; componente não usa cor crua.
- Quatro superfícies próximas: fundo, navegação, leitura e painel. A diferença entre vizinhas fica entre 0,015 e 0,035 de luminosidade.
- Linhas de 1 px de baixo contraste separam áreas. Borda de campo e foco mantêm 3:1; texto, 4,5:1; corpo da página, 7:1. Medir nos dois temas.
- Sem sombra, exceto na busca e nos menus. Sem card dentro de card, gradiente, brilho, vidro ou emoji. Raio de até 6 px.
- IBM Plex Sans e Mono, já servidas pelo Lastro. Corpo 15/24, interface 13/20, código 13/20, título 24/32. Pesos 400 a 600.
- Um destaque só, para ação e foco. Cor de ramo só em marcas de ramo.
- Troca de página sem animação. Painéis em até 120 ms; nada com movimento reduzido.

## Teclado
`Ctrl+K` buscar · `C` nova página · `E` editar · `H` histórico · `D` comparar · `J`/`K` próxima e anterior · `[` navegação · `]` contexto · `Esc` fecha o que estiver aberto · `?` lista de atalhos. Nunca dentro de campo de texto, e cada um tem um botão equivalente.

## Aceite
1. Busca no código e na tela não acha mais feed, caixa no pé nem agrupamento de conversa em canal.
2. Em 1440 × 900 e 390 × 844, os quatro itens do cabeçalho aparecem sem rolar, inclusive com título de duas linhas.
3. Em 1440, texto entre 65 e 75 caracteres por linha e pelo menos 30 linhas de corpo visíveis em 900 px de altura.
4. Alguém que nunca viu o sistema acha uma página pela árvore, pela busca e pelo índice do canal, e publica um registro, só com teclado.
5. Ramo IA ausente do HTML e das respostas para quem não tem acesso. Referência a página oculta não aparece nem é contada.
6. Contraste medido nos dois temas; axe sem falha séria; sem rolagem lateral em 390 px.
7. Busca mostra resultado em até 150 ms e trocar de página em até 100 ms neste computador, com 2.000 páginas.
8. Tudo o que o roteiro atual cobre continua passando: conflito sem perder texto, senha barrada, sessão vencida, canal restrito.
9. Nenhuma dependência nova além do destaque de sintaxe, carregado só quando há código. CSP sem afrouxar.
10. A entrega lista os arquivos alterados e traz a conferência de legibilidade e densidade em 1440 px, com captura e medidas.
