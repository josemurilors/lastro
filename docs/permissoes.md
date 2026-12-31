# Permissões

O Lastro decide quem pode o quê. O AD é uma fonte de pessoas e de grupos, não o dono da regra: sem AD, tudo funciona só com contas locais; com AD, os dois convivem na mesma equipe.

Na tela, **equipe** é um conjunto de pessoas e **grupo** continua sendo um conjunto de canais.

## Peças

| Peça | O que é |
|---|---|
| **Pessoa** | conta local ou conta do AD |
| **Equipe** | pessoas adicionadas uma a uma, grupos do AD vinculados, ou os dois juntos. Tem um ou mais **responsáveis** |
| **Papel** | conjunto de poderes do sistema, dado a uma pessoa ou a uma equipe |
| **Acesso** | nível num grupo de canais ou canal, dado a uma pessoa ou a uma equipe |

Só existe conceder, nunca negar. O que a pessoa pode é a soma do que recebeu. Sem concessão, não pode.

## Papéis
Poderes, em lista fixa no código:

| Poder | Permite |
|---|---|
| `pessoas` | criar conta local, desativar conta local sem papel, criar equipes (quem cria é o responsável) |
| `canais` | criar grupos novos no espaço Humano |
| `espaco_ia` | ver e organizar o espaço IA |
| `auditoria` | ver o painel de auditoria |
| `agentes` | criar, pausar e revogar identidade de IA |

- Prontos: **Administrador** (todos os poderes, não editável) e **Membro** (nenhum; todos os que entram). Só o Administrador cria, edita e dá papéis, com nome e a combinação que quiser.
- **Equipe com papel é protegida:** só o Administrador muda quem está nela, seus responsáveis e seus vínculos com o AD.
- Nas outras equipes, quem muda os membros é o responsável. Dar acesso a uma equipe é confiar nos responsáveis dela: para prévia, aviso e "quem revela", **responsável conta como membro**, mesmo que não esteja na lista. Trocar responsável é do próprio responsável ou do Administrador. Se a equipe revela segredo, toda entrada nova avisa o responsável pelo segredo, que pode retirá-la na hora.
- `espaco_ia` vem só com o Administrador, mas pode ser dado a qualquer equipe.

## Acesso a grupos e canais

| Nível | Permite |
|---|---|
| Ver | ler, buscar, ver histórico |
| Escrever | Ver, mais criar, editar e restaurar; mover exige Escrever nas duas pontas |
| Gerenciar | Escrever, mais renomear, ordenar, arquivar e mudar quem acessa; no grupo, também criar canais nele |

- "Todos os que entram" é uma opção da lista, com seu próprio nível. Um canal de avisos pode ser Ver para todos e Escrever para uma equipe.
- O canal herda do grupo ou tem lista própria. Lista própria só **restringe**: vale o menor nível entre o do grupo e o do canal.
- Quem cria um grupo recebe Gerenciar nele. Todo grupo ou canal precisa de alguém ativo com Gerenciar, ou a mudança que o deixaria sem ninguém é recusada; desligamento de pessoa não é recusado, e a emergência resolve.
- Ser Administrador **não** mostra canal restrito. Na primeira entrega, quem libera é quem gerencia o canal ou a conta de emergência. "Assumir acesso" fica para a segunda entrega.
- Mover informação para onde mais gente vê pede confirmação com quem passa a ver, e avisa que as **revisões antigas vão junto**. Entre IA e Humano vale também `docs/espacos.md`.
- O espaço IA não usa esta lista: quem entra é quem tem `espaco_ia`.

Subgrupo não tem lista própria: vale sempre a do grupo de cima, inteira (o banco recusa linha em `acessos` para subgrupo). `GET /categorias/{id}/acessos` devolve a do grupo de cima; `PUT` é recusado. Canal de subgrupo pode ter lista própria, como qualquer canal. Grupo apagado não dá nível a ninguém ([canais](canais.md)).

## Senhas
- Cada segredo tem a lista de quem revela: pessoas ou equipes. É preciso estar nela **e** ter Ver no canal onde o segredo nasceu.
- Escrever num canal não dá direito de revelar.
- Cada segredo tem um responsável, que começa sendo quem o criou. Só ele, ou o Administrador com motivo e aviso, muda a lista. Trocar o valor exige poder revelar.
- Ao criar, a pessoa escolhe quem revela; ela mesma entra na lista. Nada fica marcado por padrão.
- Incluir uma equipe mostra seus membros e responsáveis. Quem entra depois na equipe também passa a revelar, e a tela diz isso.
- Papel nenhum revela segredo. O Administrador pode se incluir, com rastro: a trava é a auditoria, não a impossibilidade.

## Contas locais
- Quantas forem precisas, criadas na tela. A senha inicial é aleatória, aparece uma vez, vence em 72 h e só serve para escolher outra. Refazer a senha de outra pessoa é só do Administrador, porque dá para entrar no lugar dela: pede a própria senha de novo, encerra as sessões e confirmações da conta, fica na auditoria e a pessoa vê o aviso ao entrar. Não vale para o último Administrador local, nem para a emergência.
- Login único entre locais. Se uma pessoa do AD tiver o mesmo login, as duas existem separadas, cada uma com sua marca. A entrada pergunta "Conta local" ou "Rede"; uma nunca cai para a outra.
- Sessão, confirmação e troca de senha são sempre ligadas ao **id** da conta. Ausência de identificador do AD não significa nada: hoje significa acesso total, e isso precisa acabar **antes** da segunda conta local existir.
- A conta de `infra/conta-local.sh` continua como **emergência**, com marca explícita no código e fora de Pessoas, equipes e papéis: vê tudo, não depende de tabela de permissão e recupera o sistema se todos perderem acesso.
- Primeira subida: a emergência cria o primeiro Administrador. A tela insiste nisso até existir um Administrador **local** com senha definitiva, para o sistema não depender do AD. Cada entrada dela aparece na auditoria e num aviso para os Administradores. Não aparece em Pessoas, e a senha dela só se refaz por `infra/conta-local.sh`, na máquina. Ela pode devolver o papel de Administrador a alguém sem ter papel.
- Desativar conta local vale na hora. O nome continua nos documentos com `(desativado)`.

## AD como complemento
- Uma equipe pode vincular grupos do AD. Quem está no grupo entra na equipe; quem sai do grupo sai, exceto se também foi adicionado à mão. A tela mostra de onde vem cada pessoa.
- Pessoa do AD pode ser adicionada à mão a qualquer equipe e receber papel, sem mexer no AD.
- Conta desativada no AD, ou fora de `LDAP_GRUPO_ACESSO`, não entra e perde a sessão aberta, mesmo com permissões dadas à mão ou sendo Administrador. AD fora do ar não desativa ninguém e não impede contas locais.
- O que vem do AD tem validade: sem conferência bem-sucedida em 60 minutos, fica suspenso, até o AD voltar, o que veio **só** por grupo do AD e, para toda pessoa do AD, papéis e revelar segredo. Também fica suspenso mudar permissão: acesso, equipes, quem revela e mover entre canais. Ler e escrever dados à mão continuam até a sessão vencer, porque é quando o AD cai que a equipe mais precisa da documentação. Por isso a tela recomenda que cada Administrador tenha também conta local. Falha ao conferir uma pessoa não interrompe a conferência das outras.
- Vínculo usa o identificador fixo do grupo (`objectGUID`), não o nome, inclusive nos grupos aninhados: renomear no AD não quebra, e outro grupo criado com o nome antigo não ganha acesso.
- `LDAP_GRUPO_ACESSO` continua dizendo quem do AD pode entrar. `LDAP_GRUPO_ADMIN` vira opcional: se existir, é vinculado, uma única vez, a uma equipe **nova** de administradores; depois manda a tela. O vínculo nasce pendente, e a emergência confirma o grupo. Nunca se reaproveita uma equipe pelo nome: se `Administradores` já existir, a nova recebe outro nome. Reiniciar não devolve papel retirado.

## Travas
- Papéis, equipes com papel, senha de outra pessoa e vínculo do AD: só Administrador. Não há comparação de "quem pode mais".
- O último Administrador **local e direto**, com senha definitiva, não pode ser removido, desativado nem perder o papel. Quem é Administrador só pelo AD não conta. Desligamento no AD sempre vale; se sobrar ninguém, a emergência recupera.
- Mudanças de permissão entram numa fila única no banco. Na mesma transação da gravação e da auditoria, tudo é conferido de novo: quem pede ainda pode, a prévia ainda é verdadeira e o último Administrador continua. Prévia vencida volta para a pessoa confirmar.
- Mudar permissão exige senha confirmada nos últimos 10 minutos.
- Mudança feita **no Lastro** vale no pedido seguinte, com a sessão aberta: a permissão é lida a cada pedido. Mudança feita **no AD** vale na próxima conferência.
- Toda concessão, retirada e vínculo vai para a auditoria com antes e depois.
- Grupo do AD vinculado a uma equipe com papel de Administrador mostra aviso: quem controla esse grupo no AD controla o Lastro.
- Identidade de IA nunca recebe papel, nem entra em equipe.
- A permissão é conferida de novo na transação que grava documento ou segredo, com a linha travada: quem perdeu o acesso no meio do caminho não grava.
- Nome de equipe não pode ser igual ao de um grupo do AD vinculado a outra equipe, nem o contrário.

## Tela
- **Pessoas**, **Equipes** e **Papéis** num só lugar, "Pessoas e acesso". Busca, filtro local ou rede.
- Em grupo e canal, "Quem acessa": lista com pessoa ou equipe e o nível, no mesmo formato em toda parte.
- Antes de salvar mudança que abre ou fecha acesso, mostrar quem ganha e quem perde. Vale para listas, equipes, papéis, "quem vê" e para mover canal ou documento. Se parte do efeito está onde a pessoa não enxerga, aparece sempre a mesma frase, sem quantidade: "há efeitos em lugares que você não vê". A confirmação vale para o efeito inteiro, inclusive o oculto, e para quem do AD está com a conferência vencida.
- Em toda parte: filtrar **antes** de contar, paginar ou avisar. `encontrada_em` deixa de dizer quantos lugares ocultos existem; diz só "pode haver outros lugares que você não vê", sempre com o mesmo texto. Auditoria segue a mesma regra.

## Migração
Cada caso é tratado à parte, nunca por uma regra geral para nulo:
- **Grupo do Humano sem restrição:** "Todos os que entram: Escrever".
- **Canal do Humano sem restrição:** continua herdando.
- **Grupo ou canal restrito:** equipe com o mesmo nome, vinculada ao grupo do AD, com Escrever.
- **Espaço IA:** nada é convertido; vale `espaco_ia`.
- **Quem administra hoje** (`LDAP_GRUPO_ADMIN`): equipe Administradores.
- **Segredos:** mantêm quem revela; responsável é quem criou.
- Nome de grupo ainda não resolvido no AD fica **pendente**, sem dar acesso. O Administrador confirma qual é o grupo, vendo nome e local no AD, antes de ativar. Vínculo já feito nunca é refeito pelo nome.
- Ninguém ganha acesso que não tinha: teste compara antes e depois, pessoa por pessoa.

## Aceite
1. Sem AD: três contas locais, duas equipes e um papel próprio funcionam de ponta a ponta.
2. Equipe mista, com conta local, pessoa do AD à mão e grupo do AD vinculado; tirar do grupo tira só quem veio por ele.
3. Matriz de rotas por nível (nenhum, Ver, Escrever, Gerenciar) e por poder, com palavra-isca. Rota sem linha na matriz faz o teste falhar.
4. Tentativas de subir de poder falham: dar a si mesmo, por equipe, por papel editado, por vínculo do AD, por conta criada, por senha refeita e por pedidos simultâneos (adicionar membro enquanto a equipe ganha papel).
5. Último Administrador protegido também com dois pedidos ao mesmo tempo.
6. Retirada de acesso vale no pedido seguinte, com a sessão aberta.
7. Migração em cópia com canais restritos: ninguém ganha acesso.
8. Canal oculto não aparece em total, aviso, prévia, auditoria nem em `encontrada_em`.
9. Segunda conta local sem permissão nenhuma não vê nada restrito: a falta de identificador do AD não dá acesso.
10. AD fora do ar por mais de 60 minutos: pessoa do AD perde papel, revelar e o que veio de grupo do AD, e mantém ler e escrever dados à mão; conta local não muda.
11. Roteiro no navegador só com teclado, axe sem falha séria, em 1440 e 390.
12. Refazer senha derruba sessão e confirmação abertas; é recusado para o último Administrador local e para a emergência.

## Entregas
1. Modelo, migração e API, com a conta de emergência explícita.
2. Telas: Pessoas e acesso, "Quem acessa", entrada Conta local ou Rede.
3. Depois, sem abrir brecha enquanto faltar:
   - **Ver como**, só para o Administrador: escolher uma pessoa e ver grupos e canais que ela enxerga, com nível e motivo. O resultado é o que **os dois** podem ver; o resto não aparece nem como linha vazia, total ou motivo.
   - **Assumir acesso** a um canal: antes de confirmar mostra só um código, sem nome; pede motivo, audita e avisa quem gerencia; vale só para aquele canal e acaba ao ser retirado ou quando a pessoa perde o papel.
   - Lista de grupos e canais **sem responsável**.

## Aceito como limite
Quem é responsável por uma equipe pode incluir a si ou a outros nela. Exigir aprovação de cada concedente travaria o dia a dia; a proteção é saber quem são os responsáveis antes de conceder, o aviso e a auditoria.

Quem cria ou renomeia grupo ou canal descobre que um nome já está em uso, mesmo oculto. Permitir nomes repetidos confundiria mais do que protege: não ponha informação sensível no nome.
