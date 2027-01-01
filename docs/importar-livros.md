# Importar livros e documentos pela tela: especificação

> **Especificação aprovada em 2026-12-31.** Prontos os passos 1 a 4 da [Ordem](#ordem): a gravação separada do terminal, o conversor (`docker compose --profile livros`), as [rotas](#rotas) e a tela. A auditoria de segurança do passo 3 foi feita e os achados, corrigidos. Faltam o OCR (passo 5) e medir com um livro grande. A tela foi testada no navegador com respostas simuladas e, à mão, com o conversor real: o manual da Libtasn1 (PDF de 250 KB) virou 9 capítulos em 2,3 s. A primeira entrega traz Markdown, EPUB e PDF com texto; o OCR vem depois, medido com um livro real. Até lá, PDF sem texto é recusado com essa explicação.

Trazer uma biblioteca pessoal para o Lastro, sem terminal, para a IA usar como referência. O arquivo vira Markdown: **um livro é um canal, um capítulo é uma página**.

```text
Grupo escolhido
└── Nome do livro                    canal
    ├── Sobre o livro                autor, edição, arquivo de origem e sumário
    ├── Introdução · Nome do livro
    └── Capítulo 1 · Nome do livro
```

## Uso
1. No espaço IA, **Importar livro**, ao lado de + Grupo e + Canal. Escolher ou arrastar um arquivo.
2. A conversão mostra andamento e Cancelar. Fechar a aba não perde o trabalho: a prévia fica disponível por 24 h.
3. **Prévia**, sem nada gravado no espaço: grupo (existente ou novo), nome do canal e lista de capítulos com tamanho e começo do texto. Dá para renomear, juntar com o anterior, dividir num título e desmarcar.
4. **Importar** grava tudo ou nada e abre o canal.

A prévia avisa quando:
- os capítulos foram deduzidos e não lidos do sumário do arquivo;
- o texto veio de OCR: diz quantas páginas e marca as de leitura duvidosa, com o número da página para conferir no original;
- já existe canal com esse nome no grupo. Exige outro nome ou **Atualizar este livro**, se veio da mesma importação. Nunca mistura dois livros;
- há linha com cara de senha: mostra capítulo e linha, sem o valor. O valor é trocado por um marcador **antes** de a prévia ser gravada. Corrigir a linha ou desmarcar o capítulo; não há como ignorar o filtro;
- imagens, tabelas ou notas de rodapé ficaram de fora ou perderam a forma.

## Formatos

O tipo é o do conteúdo, nunca o do nome.

| Formato | Capítulos | Fica de fora |
|---|---|---|
| Markdown | títulos de nível 1; se só houver um, os de nível 2 | imagens |
| EPUB | sumário do livro (`nav` ou `ncx`); sem ele, a ordem dos arquivos | imagens, estilos, scripts |
| PDF | sumário embutido; sem ele, títulos deduzidos pelo tamanho da letra; sem isso, blocos de páginas | imagens, colunas de tabela |

- **PDF:** junta linhas em parágrafos, desfaz a hifenização de fim de linha e tira cabeçalho, rodapé e número que se repetem. Página com duas colunas e fórmula podem sair fora de ordem.
- **PDF escaneado:** a página quase sem texto passa por [OCR](#ocr); as outras usam o texto que já têm.
- Arquivo com senha ou com DRM é recusado. O Lastro não remove proteção.
- DOCX não entra nesta entrega.

## OCR
- Tesseract, com português e inglês, dentro do conversor. Nada sai da máquina e nenhum modelo de IA é chamado.
- Só quando precisa, página por página: `pdftoppm` gera a imagem em 300 dpi, o Tesseract lê e a imagem é descartada.
- Antes de começar, a tela diz quantas páginas precisam de OCR e pede para confirmar o idioma. Depois mostra "página 40 de 320", com Cancelar.
- Usa metade dos núcleos, para o Lastro continuar respondendo. Outro arquivo espera na fila.
- Sem sumário no PDF, os capítulos vêm da altura das letras lidas; erram mais que no PDF com texto, e a prévia avisa.
- Página de confiança baixa entra com a marca `[leitura duvidosa: página 41]`, para a IA não citar erro de leitura como certeza.
- Letra manuscrita, fórmula e tabela saem mal. Foto torta ou escura também.

## Páginas
- Título `Capítulo · Livro`: vários livros têm "Introdução", e `abrir` por título ficaria ambíguo.
- Ordem do livro mantida. Títulos internos descem para os níveis 2 e 3, que têm âncora e aparecem na busca.
- Capítulo acima de 256 KB é dividido nas seções, com "(parte 2)".
- Trecho de mais de 8 KB sem título ganha um: `### Páginas 41 a 44` no PDF, `### Parte 2` nos outros. `abrir` devolve até 12.000 bytes por seção, e a página serve para citar.
- "Sobre o livro" não traz edição: o conversor não a lê.
- `descricao` de até 160 bytes com os títulos das seções; sem seções, a primeira frase. Nenhum modelo é chamado. Dá para editar na prévia.
- As páginas nascem "não revisado", como o resto do espaço IA.

## Conversão isolada
A API só aceita conexão do próprio contêiner e do Caddy: o conversor não abre pedido nela. Depois de cada arquivo, processo que tenha escapado do prazo (`setsid`) é encerrado.

Livro baixado da internet é entrada não confiável, e leitor de PDF é alvo comum. Por isso ela **não roda na API**, que tem acesso às senhas do banco e do cofre.

- Serviço `conversor` no Compose: sem segredo, volume, porta publicada ou saída; só a API o alcança, numa rede própria, como o `modelo`. Mesmo endurecimento dos outros, mais limite de memória e de processos.
- PDF por `pdftohtml -xml` (Poppler), que entrega sumário, página, posição e tamanho da letra. EPUB lido em Rust, sem extrair para o disco e sem buscar entidade ou endereço externo.
- Um arquivo por vez na instalação inteira, um processo por arquivo, encerrado no prazo. Fila de até 5 arquivos, uma importação pendente por pessoa e 500 MB somados em espera; acima disso, recusa clara.
- A API trata a resposta como texto de estranho: confere tamanho e forma, tira HTML e passa o filtro de senhas.
- O texto do livro é dado, nunca ordem. Vale o aviso que `lembrar` e `abrir` já dão.

| Limite | Padrão |
|---|---|
| Arquivo (`LIVRO_MAX_MB`) | 100 MB |
| Páginas do PDF | 3.000 |
| EPUB aberto, somado | 300 MB, 5.000 itens |
| Markdown gerado | 20 MB, 1.000 páginas do Lastro |
| Tempo de conversão, sem OCR | 3 min |
| OCR | 1.000 páginas, 1 min por página, 2 h no total |
| Memória do conversor | 1 GB |
| Envios por pessoa | 20 por hora |

Os valores de PDF e OCR são ponto de partida: medir com livros reais antes de fechar.

## Onde fica
- Tabela `importacoes`: id aleatório, autor, nome e SHA-256 do arquivo, estado, resultado em JSON, criada em. Só o autor vê. Some ao importar, ao cancelar ou depois de 24 h. Uma por pessoa.
- Enquanto converte, o arquivo fica só na memória da API (até 500 MB somados). Se a API reiniciar, a importação fica em `falhou` e pede novo envio.
- Linha com cara de senha (inclusive em bloco de código), chave, senha cadastrada ou `||valor||` é trocada por um marcador antes de a prévia ser gravada; a conferência olha o texto também sem o escape da conversão. Para pôr o texto certo, edite a página depois de importar.
- Senha cadastrada conta no limite de palpites das outras escritas: cada uma, uma vez por arquivo; acima de 5 em 15 minutos a importação falha e nada dela é mostrado. O `motivo` não a distingue de uma linha com cara de senha.
- A resposta do conversor vai até 32 MB, com até 2.000 avisos (o resto é descartado), e a tarefa inteira tem 25 minutos.
- **O arquivo original não é guardado.** Fica o SHA-256 em "Sobre o livro".
- A gravação usa a do [pacote](pacote.md), com `livro-<id aleatório>` como identidade, guardada no canal (`canais.livro`, com o SHA-256 do arquivo; só o mesmo arquivo atualiza): o nome não serve, porque o pacote procura só por identidade e caminho, e dois livros homônimos se misturariam. Atualizar não duplica nem sobrescreve o que foi editado no Lastro.
- No modo livro, **qualquer conflito ou página barrada cancela a gravação inteira**. O pacote de terminal continua gravando o que dá. Descrição editada no Lastro também conta como conflito; hoje o pacote a sobrescreve. 

## Quem pode
- Só administrador, pela tela, e só no espaço IA. Token de IA e token de pessoa são recusados.
- Para levar um livro ao espaço Humanos, vale o mover que já existe.
- Auditoria: `livro.importado` com canal, contagem e SHA-256, sem o texto.

## Rotas
| Rota | Faz |
|---|---|
| `POST /api/importacoes?nome=arquivo.pdf` | corpo binário; devolve `id` e começa a conversão |
| `GET /api/importacoes/{id}` | estado e prévia |
| `POST /api/importacoes/{id}/aplicar` | grupo, canal e capítulos escolhidos; grava tudo ou nada |
| `DELETE /api/importacoes/{id}` | cancela e apaga (204) |

- Mesma sessão e `x-csrf` das outras escritas; com cabeçalho `Origin`, ele precisa ser o do próprio Lastro. Só administrador, pela tela: os outros e os tokens recebem 403 ou 401; outro administrador recebe o mesmo 404 de importação inexistente.
- No lugar de `{id}` vale `atual`, a própria importação (404 se não há): é como a tela reencontra o trabalho depois de fechada.
- Todo erro é `{"erro": "texto"}`, com os campos a mais indicados abaixo.

### Enviar
O corpo é o arquivo, com `Content-Length` (o `fetch` com um `File` manda sozinho). Resposta 202:

```json
{ "id": "32 caracteres hexadecimais" }
```

| Status | Quando |
|---|---|
| 409 `{"erro", "id"}` | já há uma importação sua convertendo ou pronta: mostre-a ou cancele |
| 422 | arquivo vazio, acima de `LIVRO_MAX_MB` ou sem `Content-Length`; envio seu ainda em andamento |
| 429 | 20 envios na última hora, ou 5 palpites de senha em 15 minutos |
| 503 | conversor desligado (o texto diz como ligar), ou fila cheia (5 arquivos ou 500 MB) |

### Estado e prévia
```json
{
  "id": "…", "arquivo": "redes.pdf", "sha256": "64 hex",
  "estado": "convertendo | pronta | falhou",
  "erro": "só em falhou, senão null",
  "criado_em": "2026-12-31T12:00:00Z",
  "previa": {
    "titulo": "Nome do livro ou null", "autor": "Autor ou null",
    "avisos": ["capítulos deduzidos…"],
    "capitulos": [{
      "origem": 0, "titulo": "Capítulo 1", "descricao": "até 160 bytes", "bytes": 1234,
      "comeco": "primeiros 300 caracteres",
      "secoes": [{ "secao": 1, "titulo": "Portas" }],
      "avisos": ["imagens ficaram de fora"],
      "retiradas": [{ "linha": 2, "motivo": "linha com cara de senha" }]
    }]
  },
  "mesmo_arquivo": [{ "grupo": "Estante", "canal": "Redes", "canal_id": 7 }]
}
```

- `previa` é `null` enquanto converte e quando falha. A tela consulta de tempos em tempos.
- `retiradas`: a linha já foi trocada por um marcador; o valor não existe mais em lugar nenhum do Lastro.
- `mesmo_arquivo`: canais que vieram deste arquivo, os únicos que aceitam `atualizar`.

### Aplicar
```json
{
  "grupo": "Estante",
  "canal": "Redes",
  "atualizar": false,
  "capitulos": [
    { "origem": 0 },
    { "origem": 1, "titulo": "Outro nome", "descricao": "Outra linha",
      "dividir": [{ "secao": 1, "titulo": "Portas", "descricao": "opcional" }] },
    { "origem": 3, "juntar": true }
  ]
}
```

- `grupo`: nome de um grupo do espaço IA; se não existir, é criado. `canal`: o nome do livro, que entra nos títulos.
- `capitulos`: os escolhidos, em ordem crescente de `origem`; quem não está na lista fica de fora. O texto não vai no pedido.
- `titulo` e `descricao` são opcionais. `juntar` põe o texto no fim da página anterior da lista. `dividir` começa uma página em cada `secao` citada (ordem crescente).
- Campo desconhecido é 400.

Resposta 200, e a importação deixa de existir:

```json
{ "canal_id": 7, "grupo_id": 3, "novas": 12, "atualizadas": 0, "iguais": 0 }
```

Nas recusas nada é gravado e a prévia continua:

| Status | Corpo |
|---|---|
| 409 | `{"erro", "pode_atualizar": true ou false}`: já existe canal com o nome; `true` só se veio do mesmo arquivo |
| 409 | `{"erro", "conflitos": [{"pagina": "título ou null", "motivo"}]}`: editada, arquivada ou movida no Lastro |
| 422 | `{"erro", "barradas": [{"pagina", "linha", "motivo"}]}`; `pagina` e `linha` são `null` quando um título, descrição ou texto mandado traz senha cadastrada ou chave |
| 429 | `{"erro": "muitas tentativas, aguarde"}`: 5 palpites de senha em 15 minutos |
| 422 | `{"erro"}`: prévia não pronta, lista vazia ou fora de ordem, título vazio, descrição longa, grupo arquivado, ou `atualizar` sem o livro no grupo |
| 422 | `{"erro", "campo": "grupo" ou "canal"}`: nome com senha ou chave |

## Ordem
1. Separar a gravação do pacote do terminal, sem mudar o comportamento.
2. Conversor, com os três formatos e os limites.
3. Rotas e `importacoes`; auditoria de segurança.
4. Tela. **Fim da primeira entrega.**
5. OCR no conversor, medido com um livro escaneado real: tempo por página, memória e acerto.

## Aceite
1. Um livro em cada formato vira canal com os capítulos na ordem certa, e `lembrar` acha um trecho do meio do livro.
2. PDF com sumário usa o sumário; sem sumário, a prévia diz que deduziu.
3. PDF com senha, corrompido, ZIP com nome `.epub` e HTML com nome `.pdf`: recusa clara, e a API segue respondendo.
4. Bomba de descompressão, EPUB com `..`, entidade externa e PDF que trava o leitor: contidos nos limites.
5. De dentro do conversor não se alcança banco, cofre nem internet, e não há segredo montado.
6. Dois livros com o mesmo nome não se misturam. Importar o mesmo de novo não muda nada; capítulo editado no Lastro não é sobrescrito.
7. Falha no meio da gravação não deixa canal nem página.
8. Outro administrador não vê a prévia alheia; pessoa comum e tokens são recusados em todas as rotas.
9. Linha com cara de senha não entra e o valor não aparece na tela, no registro nem na auditoria.
10. (Entrega do OCR) PDF escaneado em português entra por OCR com os acentos certos; PDF misto só passa por OCR nas páginas sem texto; cancelar para o processo; página ilegível sai marcada.
11. Tudo por teclado, andamento anunciado ao leitor de tela, sem rolagem lateral em 390 px.

## Fora
DOCX, imagens do livro, guardar o original, vários arquivos de uma vez, importar por endereço da internet, resumo por IA.
