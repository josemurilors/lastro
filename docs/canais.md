# Canais: especificação

Equipes organizam a documentação em grupos; cada grupo tem canais (um setor, uma unidade, um sistema); cada canal guarda informações. Parte é restrita. O uso é o de um chat por canais, que a equipe já conhece; a diferença é que cada envio é uma **informação** com título, histórico e edição por colegas, não uma mensagem solta. O Lastro segue esse modelo, para a mudança não exigir reaprender onde as coisas ficam.

## Modelo
- `categorias` (na tela, "grupo"): id, nome, ordem, pai_id, arquivada_em, apagada_em, apagada_por. Nome único por espaço entre os não apagados, subgrupos inclusive.
- Subgrupo: um nível só, no espaço do grupo de cima, que não muda depois de criado. Criar exige Gerenciar no de cima. Arquivar o de cima arquiva junto; reativar traz só os que foram arquivados com ele.
- Apagar grupo é lógico: ele, os subgrupos, canais, páginas e senhas somem para todos, inclusive a conta de emergência e as IAs; nada sai do banco. Pede Gerenciar no grupo e em todos os canais dentro, e senha confirmada; IA e token não apagam. Fica na auditoria (`categoria.apagada`), para quem veria o grupo e a emergência.
- Restaurar é só por SQL, como `lastro_dono` (leva também os subgrupos apagados junto; se o nome já foi reusado, renomeie antes):
  ```sql
  UPDATE categorias SET apagada_em = NULL, apagada_por = NULL
  WHERE (id = 42 OR pai_id = 42) AND apagada_em = (SELECT apagada_em FROM categorias WHERE id = 42);
  ```
- `canais`: id, categoria_id, nome único dentro da categoria sem diferenciar caixa, grupo_leitura (nulo: herda da categoria), ordem, arquivado_em, criado_por. Endereço pelo id, com o nome só para leitura (`/canais/12-engenharia`).
- Na tela, "grupo" é o conjunto de canais e "quem vê" é o grupo do AD. Nunca usar "grupo" para os dois.
- Canal com grupo_leitura próprio restringe mais: a pessoa precisa passar pela categoria **e** pelo canal.
- Todo documento pertence a um canal. O espaço (Humano ou IA) é do grupo: ver `docs/espacos.md`.
- Migração nova (`0002`), sem editar a `0001`: já há instalações. Documentos existentes vão para o canal `geral` do grupo `Geral`.
- Criar, renomear, ordenar, restringir e arquivar grupo ou canal: só administrador, sempre auditado. Mover documento de canal: quem enxerga os dois, auditado.

## Quem vê o quê
Quem não está no grupo do canal não sabe que ele existe nem o que há nele. A regra vale na API, em um lugar só, para **toda** saída: lista de canais, feed, busca, documento, revisões, diff, histórico, restaurar, links, segredos e `encontrada_em`.
- Documento de canal restrito responde 404, igual a inexistente.
- Link para documento que a pessoa não vê aparece como sem destino.
- `encontrada_em` lista só o que a pessoa vê e diz quantos outros lugares existem, sem nomes.
- Segredo criado num canal restrito usa o grupo do canal por padrão. O rótulo só aparece para quem está no grupo.
- A conta local vê tudo, como já acontece com segredos.
- Teste em matriz: cada rota que devolve conteúdo é chamada por quem está fora do grupo, e uma palavra-isca não pode aparecer em nenhuma resposta. Rota nova sem linha na matriz faz o teste falhar.

## Informação em blocos
O **+**, à esquerda da caixa de escrever, abre o editor em blocos. Enviar cria **uma** informação, com um título, um autor e um histórico. É um documento como qualquer outro: editar gera revisão, e o diff compara a informação inteira.

| Bloco | Uso | Como fica no Markdown |
|---|---|---|
| Texto | explicação, passo a passo, lista | parágrafos, listas, títulos |
| Campos | pares nome e valor: IP, login, telefone, patrimônio | linhas seguidas `Campo: valor` |
| Senha | nome e valor; vai para o cofre ao salvar | `Senha: {{secret:id}}` |
| Código | comando, configuração, log | bloco cercado, com linguagem opcional |

- O que se guarda é Markdown, não uma estrutura própria: busca, diff, exportação e memória para IAs continuam funcionando. Abrir e salvar sem mexer não muda um caractere; o que o editor não reconhece fica num bloco de Texto, intacto.
- Escrever direto na caixa, sem abrir os blocos, também cria uma informação. O que já foi digitado passa para os blocos ao clicar no **+**.
- Dentro dos blocos, `Enter` no fim de um bloco cria outro e `Ctrl+Enter` envia; `/` num bloco vazio escolhe o tipo; dá para mover e remover blocos por botão e por teclado. Remover tem desfazer.
- Colar várias linhas `Campo: valor` cria um bloco de Campos. Se um nome parecer de senha (`senha`, `pin`, `password`, `chave`), a linha vira bloco de Senha, visível para a pessoa conferir antes de salvar.
- Quem prefere pode alternar para o texto em Markdown.
- Imagem: [anexos](anexos.md). Outros arquivos ficam para outra entrega. O seletor de blocos não mostra o que não existe.

## Senha
O bloco Senha e o atalho `||valor||`, conhecido de chats e aceito em Texto e Campos, seguem o mesmo caminho:
- Ao salvar, a API troca cada `||valor||` por `{{secret:id}}` e grava o valor no cofre **antes** de salvar o texto. O valor nunca chega ao banco, ao histórico, ao diff ou ao log.
- O rótulo vem do que está antes na linha (`Senha`, `PIN`) e do título. O grupo é o do canal; canal aberto exige escolher o grupo.
- Vale para valor curto, como PIN, que o filtro de senhas não consegue reconhecer sozinho.
- Sem cofre, ou se o cofre falhar, o salvamento é recusado, explicando o motivo, e os blocos continuam na tela. Nunca salvar em claro como alternativa.
- Linha como `Senha: abc` fora de um bloco Senha gera um aviso antes de salvar, com "Guardar no cofre" e "Não é senha".
- Na leitura aparece como tarja com "Mostrar", que segue as regras de revelar.
