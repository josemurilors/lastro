# Telas: especificação da primeira entrega

Objetivo: usar o Lastro no navegador no lugar de um chat de equipe por canais, com o mesmo fluxo: escolher o canal, ler de cima para baixo, escrever embaixo. Quem vem do Discord não deve precisar de explicação. Copia-se o fluxo, não a marca, as cores ou os ícones. Sem memória para IAs, grafo, terminal ou tela de auditoria nesta entrega.

## Direção
- **Produto:** livro de ocorrências da equipe, em que cada mudança tem dono.
- **Caráter:** exato, denso, calmo.
- **Mundo:** sala de servidores, etiqueta de cabo, caderno de plantão.
- **Momento rico:** o diff. O resto fica neutro.
- **Assinatura:** a etiqueta de revisão `r14 · mferreira · 14:32`, em mono, igual no feed, no documento, no histórico e no diff.

Sem cards inchados, gradiente, brilho, emoji, avatar decorativo, estatística de enfeite ou painel de boas-vindas.

## Layout
Três áreas em tela cheia, só tema escuro nesta entrega. Os canais seguem `canais.md`.
- **Esquerda, 256 px:** busca, Novidades (feed geral), grupos que recolhem, com seus canais, cadeado nos restritos e **+** no grupo para o administrador criar canal; no topo, para o administrador, os botões **Humano** e **IA**, com os grupos do espaço atual abaixo (ver `docs/espacos.md`); Segredos, Pessoas, quem está logado e Sair. Linhas de 32 px: cabem dezenas de canais.
- **Centro:** o canal aberto. Topo com nome, cadeado, quem vê e busca no canal. No meio, as informações em ordem de criação, a mais nova embaixo, separadas por dia; abre no fim e carrega as antigas ao subir. No pé, fixa, a caixa de escrever com o **+** à esquerda. Também Segredos, Pessoas, Novidades e a comparação em tela cheia.
- **Direita, 400 px, só quando algo é aberto:** documento, edição, histórico ou diff do registro escolhido. Fecha com `Esc`. A lista não perde a posição.
- Abaixo de 1280 px o painel direito cobre a lista. Abaixo de 768 px, uma área por vez.
- Cada tela tem endereço próprio (`/canais/engenharia`, `/documentos/12`, `/documentos/12/diff?de=1&ate=2`): recarregar, voltar e enviar o link funcionam.

## Tokens (OKLCH, escuro)
Fundo `0.18 0.012 260` · superfície `0.26 0.012 260` · elevada `0.30 0.012 260` · texto `0.94 0.006 260` · secundário `0.80 0.008 260` · discreto `0.68 0.010 260` · borda de campo `0.61 0.012 260` · destaque e foco `0.70 0.14 265` · hermes `0.78 0.09 195` · adicionado `0.78 0.15 150` sobre `0.27 0.045 150` · removido `0.78 0.12 25` sobre `0.27 0.05 25`.
Duas camadas, primitivos e semânticos; componente não usa cor crua. IBM Plex Sans e IBM Plex Mono servidas pelo próprio Lastro. Pesos 400 a 600, espaços em múltiplos de 4, números tabulares.

## Comportamento
- **Entrar:** usuário e senha. O AD só aparece se estiver ligado; com ele, a conta local fica atrás de "Entrar com conta local". A API ganha `GET /api/config`, público, só com `{ad, cofre}` booleanos. Erro não diz se o usuário existe.
- **Novidades (feed geral):** do mais novo para o mais antigo, agrupado por dia, atualiza a cada 10 s só com a aba visível. Item: autor, ação, título, resumo, `+6 −2`, **Ver diff**.
- **Importar livro:** na lateral, ao lado de + Grupo e + Canal, só para administrador; abre um diálogo com envio, andamento e prévia (ver `importar-livros.md`). Fechar não perde o trabalho; as edições da prévia ficam só na memória da aba.
- **Ver diff no canal e em Novidades:** expande no lugar até 12 linhas, com "Abrir comparação" para a tela inteira. Não perde a posição.
- **Canal:** cada informação mostra hora e autor, título e blocos, como uma mensagem. Senha aparece coberta, com Mostrar e Copiar; campos e código têm Copiar. Informação longa recolhe depois de cerca de 20 linhas, com "Ver tudo". Separação por espaço, sem cards. Se chegar algo novo enquanto a pessoa lê acima, a tela não pula: aparece "1 nova informação".
- **(editado):** ao lado da hora, como no chat, mas clicável: abre o diff ali mesmo, com quem editou e quando. A informação não muda de lugar ao ser editada.
- **Ações ao passar o mouse, ao focar e por toque:** Editar, Histórico, Copiar link e Arquivar. Qualquer pessoa que vê o canal pode editar.
- **Caixa de escrever:** "Escrever em #engenharia". `Enter` envia e `Shift+Enter` quebra a linha. A primeira linha vira o título. Colar uma ficha de várias linhas abre os blocos já separados, para conferir antes de enviar. `↑` com a caixa vazia edita a última informação da própria pessoa.
- **+ :** abre o editor de blocos no lugar da caixa, crescendo para cima, sem sair do canal. `Esc` volta à caixa sem perder o que foi escrito.
- **Trocar de canal** guarda o rascunho de cada um na memória da aba. `Ctrl+K` abre a troca rápida de canal por nome.
- **Administrar grupos e canais:** criar, renomear, trocar categoria, restringir a um grupo e arquivar, só para administrador.
- **Documento:** Markdown sem HTML cru. `[[link]]` navega; destino inexistente oferece criar. `{{secret:id}}` vira o rótulo com botão Mostrar.
- **Editar:** o mesmo editor de blocos, no lugar da informação, com motivo opcional e alternância para Markdown em `textarea` mono. Rascunho guardado na memória da aba; sair com texto não salvo pede confirmação. **Nunca gravar rascunho em armazenamento do navegador:** pode conter senha.
- **Conflito (409):** mantém o texto da pessoa e mostra o diff entre ele e a versão atual, com "Continuar sobre a versão atual". Nunca descarta texto.
- **Senha no texto (422):** diz em qual campo e leva a Segredos. 429 explica a espera.
- **Histórico:** escolher duas revisões para comparar. Restaurar mostra o diff antes de confirmar.
- **Segredos:** rótulo, tipo, grupo e troca. Criar devolve o placeholder com botão copiar, avisa se `protegida` é falso e lista `encontrada_em` com links. Mostrar pede a senha quando vier 428, esconde após 30 s e ao trocar de aba, e o valor nunca entra em URL, título, log ou estado guardado. Sem cofre, a tela explica como ligar.
- **Autor desativado:** `Nome (desativado)` em todo lugar que mostra autor.
- **Estados:** carregando, vazio, erro e sem permissão em cada tela. Sessão vencida volta para Entrar sem perder o texto digitado.
- **Teclado:** `J`/`K` percorre as informações, `D` abre o diff, `Esc` fecha, `/` busca. Atalho não dispara dentro de campo.

## Acessibilidade
WCAG 2.2 AA. Tudo por teclado, foco visível, foco preso e devolvido em diálogo, diff com `+`/`−` e `ins`/`del` além da cor, avisos em `aria-live`, alvos de pelo menos 24 px (44 px no celular), sem rolagem lateral em 390 px, movimento de até 160 ms e nenhum com movimento reduzido.

## Segurança
CSP atual sem afrouxar: nada de `unsafe-inline`, CDN ou fonte externa. Link de documento só `http`, `https` e `mailto`. Imagem externa vira link, para não avisar terceiros que o documento foi aberto.

## Aceite
1. Roteiro automático no navegador: entrar, criar grupo, canal aberto e canal restrito, enviar pela caixa e pelo **+** com blocos de Texto, Campos, Senha e Código, colar uma ficha, editar, ver diff no feed e na tela, restaurar, conflito com duas sessões sem perder texto, senha barrada, guardar e mostrar segredo, sair.
2. Conta fora do grupo não vê o canal restrito na lista, na busca, em Novidades nem pelo endereço direto.
3. HTML e `javascript:` num documento não executam.
4. Nenhum erro no console, inclusive de CSP, e nenhum pedido a outro host.
5. Capturas em 1440, 1024 e 390 px de cada tela, com dados plausíveis e inventados, incluindo 40 canais em 4 grupos.
6. Verificação automática de acessibilidade sem falha séria, mais o roteiro só com teclado.
