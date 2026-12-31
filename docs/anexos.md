# Imagens nas páginas

> **Implementado**, na API e na tela. Falta reservar o espaço da imagem antes de ela carregar: a API não devolve largura e altura na leitura. Outros arquivos (PDF, planilha) esperam uma necessidade real.

Colar um print no meio da explicação, sem sair do teclado e sem mandar a imagem para fora do Lastro.

## Uso
- No editor: colar (`Ctrl+V`), arrastar ou **Imagem** em Acrescentar bloco. Várias de uma vez viram vários blocos.
- Mostra o envio em andamento, com Cancelar e Tentar de novo. Publicar espera o que falta e diz quantas são. Falha no envio nunca perde o texto.
- Cada imagem pede **descrição**, usada por leitor de tela, busca e IA. Sem ela dá para publicar, com aviso.
- Na página: largura da coluna, sem aumentar além do tamanho real; clicar ou `Enter` abre em tamanho maior, `Esc` fecha e devolve o foco. O espaço já vem reservado, para o texto não pular.
- Aviso fixo junto do envio: "Confira se não há senha na imagem. O Lastro não lê o que está escrito nela."

No Markdown: `![descrição](anexo:ID)`. Imagem de outro site continua virando link.

## O que aceita
- PNG, JPEG e WebP, até 10 MB e 40 megapixels. O tipo é o do conteúdo, nunca o do nome ou do cabeçalho enviado. SVG, GIF e HEIC são recusados com mensagem que diz o que usar.
- A API **decodifica e grava de novo** a imagem: some localização, aparelho e qualquer dado escondido; a rotação da câmera é aplicada antes. PNG continua PNG; JPEG sai com qualidade 90; WebP sai sem perda ou como PNG, se for menor.
- Cores de fotos com perfil amplo podem mudar um pouco após o tratamento.
- Limite de memória e de tempo na decodificação, e no máximo duas ao mesmo tempo. Imagem corrompida ou bomba de descompressão dá erro 422, sem derrubar a API.

## Onde fica
No Postgres (`anexos`: id aleatório, documento, autor, tipo, largura, altura, tamanho, SHA-256, conteúdo, criado em). Assim entra na mesma transação, na mesma cópia de segurança e na mesma restauração do texto. Listas e buscas nunca leem a coluna do conteúdo.
<!-- shortcut: bytes no Postgres; passar de uns 20 GB pede armazenamento próprio -->

| Variável | Padrão | Para quê |
|---|---|---|
| `ANEXO_MAX_MB` | `10` | tamanho de cada imagem |
| `ANEXOS_TOTAL_MB` | `5000` | total da instalação; perto do fim, avisa nos Registros; no fim, recusa |

Limite de 60 envios por hora por pessoa.

## Quem vê
- A imagem é **de uma página** e segue o acesso dela, pela mesma `Visao`: quem não vê a página recebe 404, igual a uma que não existe. Mudou o canal ou a permissão, muda na hora.
- Antes de publicar, só quem enviou vê. O que não entrar em nenhuma página em 24 h é apagado.
- Publicar liga à página as imagens novas de quem está publicando. `anexo:ID` de outra página não copia nem abre acesso: aparece "imagem indisponível" para quem não pode, sem dizer o motivo.
- Tirar do texto não apaga: versões antigas continuam completas.
- **Apagar de vez** existe para o print com senha: administrador, com confirmação da própria senha e motivo. O conteúdo some do banco e fica "imagem apagada por fulano em data". O registro fica nos Registros; a confirmação avisa que cópias de segurança antigas ainda a têm.
- Token de IA não envia nem lê imagem nesta entrega: recebe a descrição.

## Rotas
| Rota | Faz |
|---|---|
| `POST /api/anexos` | corpo binário; devolve `id`, `largura`, `altura`, `tamanho` |
| `GET /api/anexos/{id}` | a imagem |
| `DELETE /api/anexos/{id}` | apagar de vez |

Escrita com a mesma sessão, origem e `x-csrf` das outras. A resposta da imagem leva o tipo gravado, `nosniff`, `Content-Disposition: inline` com nome neutro, `Cache-Control: private, no-store` e política de conteúdo `default-src 'none'; sandbox`. A política das páginas não muda.

## Levar embora
`pacote.sh` exporta as imagens em `_imagens/<id>.<ext>`, com o caminho relativo no Markdown, que abre no Obsidian. Importar valida e grava de novo como no envio, dentro da mesma transação. Formato `lastro-pacote/2`; o `1` continua sendo lido.

## Aceite
1. Colar, arrastar e escolher; publicar, editar, restaurar e comparar versões com imagem.
2. Foto com localização sai sem nenhum metadado e na posição certa.
3. HTML, SVG e ZIP com nome `.png`, imagem corrompida, 41 megapixels e bomba de descompressão: 422, e a API segue respondendo.
4. Pessoa fora do canal: 404 na imagem, inclusive com o id exato; perder o acesso vale no pedido seguinte.
5. Não publicada: só o autor vê; some depois de 24 h; publicar no limite do prazo não perde a imagem.
6. Apagar de vez tira os bytes do banco e mantém a página, o histórico e a auditoria íntegros.
7. Cópia e restauração devolvem as imagens com o mesmo SHA-256. Pacote exportado, importado e exportado de novo dá os mesmos arquivos.
8. Lista de 2.000 páginas não fica mais lenta com 500 imagens no banco.
9. Leitor de tela lê a descrição; tudo por teclado; sem rolagem lateral em 390 px.
