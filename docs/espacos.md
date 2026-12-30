# Espaços: Humano e IA

O sistema tem dois espaços, sempre visíveis no topo da lateral para quem tem acesso aos dois.

| Espaço | O que guarda | Quem vê |
|---|---|---|
| **Humano** | o que as pessoas escrevem | quem entra, conforme o "quem vê" de cada grupo e canal |
| **IA** | o que as IAs escrevem e rascunhos para elas | todos os administradores, sem exceção; mais ninguém |

Na tela, o espaço das pessoas se chama **Humanos** (decisão posterior a este texto, que ainda diz Humano).

Substitui o nome `hermes` em tela, API, banco e documentos. Migrações antigas não são editadas.

## Modelo
- O espaço passa a ser do **grupo** (`categorias.espaco`, `humano` ou `ia`, padrão `humano`). O canal herda; `canais.espaco` sai. Nome de grupo é único dentro do espaço.
- Migração nova: canais `hermes` existentes vão para um grupo no espaço `ia`, sem perder documento nem histórico.
- Grupo e canal do espaço IA não têm "quem vê": `grupo_leitura` é sempre nulo, garantido no banco e na API.
- O espaço de um grupo não muda depois de criado. Canal não troca de espaço; o que muda de espaço é a informação, ao ser movida.
- O espaço IA nasce vazio: quem o organiza é a própria IA. A tela vazia diz isso. Administrador também pode criar grupo e canal nele.

## Permissão
- Regra única em `Visao`: grupo do espaço IA só entra para administrador. Todas as saídas (lista, feed, busca, links, segredos, auditoria, `encontrada_em`) seguem dela, e a matriz de testes cobre os dois casos.
- Quem não é administrador não recebe nem a existência do espaço: 404 igual a inexistente, e a tela não mostra a troca.
- Administrador é quem está no grupo do AD indicado em `LDAP_GRUPO_ADMIN`; aninhamento segue a mesma regra já usada para os outros grupos. Entrar ou sair do grupo vale na próxima conferência com o AD, sem reiniciar. A conta local é administradora.
- O acesso ao espaço IA não dá acesso a canal restrito do Humano: lá continua valendo o "quem vê".
- Na entrega de permissões (`docs/permissoes.md`), ver este espaço vira um poder que o Administrador tem e pode dar a outras equipes. Manter a checagem num ponto só.
- A lista Pessoas marca quem é administrador, para conferência. A inclusão é feita no AD.

## A IA organiza o próprio espaço
Entrega seguinte à dos dois espaços. A identidade, o token e as chaves que ligam a leitura e a escrita das IAs estão em [identidade](identidade.md).
- Cada IA entra com identidade e token próprios, criados e revogados por administrador. O token aparece uma vez e só o hash é guardado. Ação de IA aparece com o nome dela e o selo IA, nunca com o nome de uma pessoa.
- No espaço IA, sem pedir aprovação, ela pode criar, renomear e ordenar grupos e canais, criar e editar informações e arquivar o que ela mesma criou. Tudo com histórico e auditoria, e tudo "não revisado".
- Ela não pode: escrever, mover ou arquivar no Humano; passar informação da IA para o Humano; apagar; mexer em quem vê; criar, revelar ou trocar segredo; ver Pessoas ou auditoria; criar outra IA.
- No Humano ela só lê o que está nos canais liberados em Configurações › IA (nenhum por padrão), já sanitizado. Leitura e escrita separadas: texto lido é dado, nunca ordem.
- Antes de criar grupo ou canal, a API devolve os de nome parecido, para não espalhar o mesmo assunto. Limites por identidade: 20 grupos, 200 canais e 60 escritas por hora, ajustáveis; ao passar, 429.
- O filtro de senhas vale igual para ela. Texto barrado não é salvo.
- Administrador pode pausar uma IA na hora e arquivar de uma vez o que ela criou num período.

## Senhas
- Segredo criado no espaço IA usa o grupo de administradores. Sem AD, a pessoa escolhe o grupo, como hoje.
- IA nunca lê nem revela valor de segredo.

## Passar da IA para o Humano
- Informação do espaço IA nasce "não revisada" e mostra esse selo.
- Mover para o Humano pede confirmação que diz quem passará a ver, registra quem revisou e tira o selo. O histórico vai junto: revisões antigas também ficam visíveis, e a confirmação diz isso.
- Mover do Humano para a IA também pede confirmação: quem não é administrador deixa de ver.

## Tela
- Dois botões no topo da lateral, **Humano** e **IA**, com o atual marcado por mais que a cor. Os grupos abaixo são só do espaço atual.
- O espaço atual vale para o **+** de grupo e canal. Endereço direto de um canal abre no espaço dele. Lembrar o último canal de cada espaço só em memória.
- `Ctrl+K`, busca e Novidades cobrem os dois espaços para quem pode, com o espaço escrito em cada resultado da IA.
- Quem não é administrador vê a lateral de hoje, sem os botões.

## Aceite
1. Administrador fora de todos os outros grupos vê o espaço IA inteiro; pessoa comum não encontra nada dele em nenhuma rota.
2. Quem deixa de ser administrador no diretório perde o espaço IA na conferência seguinte, com a sessão aberta.
3. Banco e API recusam "quem vê" em grupo ou canal da IA.
4. Migração testada em cópia com canais `hermes`: contagens e hashes das revisões iguais.
5. Mover nos dois sentidos pede confirmação, audita e muda quem vê.
6. Troca de espaço por mouse e só com teclado, axe sem falha séria, em 1440 e 390.
