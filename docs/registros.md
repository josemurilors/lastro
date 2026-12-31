# Registros

Uma tela **Registros** na lateral, junto de Segredos e Pessoas, para responder "quem fez o quê, e quando" sem usar o terminal. Só leitura.

## Quem vê
Quem tem o poder `auditoria` ([permissões](permissoes.md)). Evento sobre canal que a pessoa não vê fica fora da lista e de qualquer total. A numeração dos eventos (`seq`) aparece, então um buraco nela revela que há eventos ocultos; aceito, porque quem tem o poder é de confiança. Quem não tem o poder não vê o item na lateral, e a API recusa.

## Atividade
- Uma linha por evento, do mais novo para o mais antigo: hora, pessoa (com "(desativado)" quando for o caso), frase em português e link para o documento, canal ou segredo.
- A frase diz o que houve: "revelou a senha *rótulo*", não `segredo.revelado`. Ação sem tradução aparece com o nome técnico, nunca some.
- Filtros: pessoa, tipo (entradas, documentos, senhas, permissões, pacotes, barrados) e período. Ficam no endereço, para compartilhar. Mais antigos sob demanda, por `seq`, sem número total.
- Importar um livro vira "importou um livro no canal" (`livro.importado`, tipo documentos): leva o canal, as contagens e o SHA-256 do arquivo, sem texto, e só aparece para quem vê o canal.
- Falhas de entrada seguidas da mesma origem viram uma linha com a contagem, que abre.
- Nunca mostra senha, valor barrado nem trecho do texto barrado.
- Baixar em CSV o que está filtrado, até 10.000 linhas; o download vira evento. Célula que começa com `=`, `+`, `-` ou `@` sai neutralizada, para a planilha não executar.

## Sistema
Estado em poucas linhas, com aviso em texto e não só em cor: auditoria íntegra (com botão de conferir), cofre aberto, última cópia boa e última conferência com o AD. O que a API não consegue saber aparece como "não sei", nunca como "tudo certo".

A última cópia é informada por `infra/copia.sh`, que grava um evento ao terminar ou falhar.

## Fora
Os registros técnicos dos contêineres continuam em `docker compose logs`: mostrá-los na tela exigiria dar à API acesso ao Docker, que equivale a administrador da máquina.

## Aceite
1. Quem não tem o poder recebe 403 e não vê o item na lateral.
2. Evento de canal oculto não aparece na lista, no filtro, no CSV nem por diferença de paginação.
3. Toda ação que o código grava tem frase; o teste falha se surgir uma sem tradução.
4. Senha e texto barrado não aparecem na tela, no CSV nem na resposta da API.
5. Com 100 mil eventos, a primeira página e cada filtro respondem em até 300 ms no computador de teste.
6. Funciona só com teclado e em 390 px; vazio, erro e demora são diferentes entre si.
