# Citação, fontes e `guardar`: especificação

Uma resposta da memória precisa poder ser conferida, e o que a IA guarda precisa dizer de onde saiu.

## Citação
- Nas respostas de `lembrar` e `abrir`, cada seção ou nota mostrada traz o endereço `/documentos/<id>?v=<revisão>#<âncora>`; sem seção, sem `#`. Conta no teto de bytes. Os "Candidatos para abrir" não levam endereço.
- A âncora é calculada no Rust (`crates/core`), com a mesma regra de `idsDeSecao` em `web/src/blocos.ts`: só títulos de nível 1 a 3 contam, repetidos ganham sufixo. Os mesmos casos de teste valem nos dois lados. `GET /documentos?q=` passa a devolver `secao: {titulo, ancora}` e a tela deixa de calcular.
- Na tela, abrir com `?v=N` menor que a versão atual mostra um aviso: "Citada na r7; esta é a r9", com ligação para a comparação das duas.
- O MCP informa a origem (`LASTRO_URL`) uma vez, no fim, para montar o endereço completo.

## Canal em `lembrar`
- Campo opcional `canal` (id), como em `mapa`. Canal que a sessão não vê responde como o inexistente, igual ao `mapa`.

## `guardar`
`POST /api/memoria/guardar`, só para token de IA (Bearer) com a chave de escrita ligada; sessão da tela e token de pessoa são recusados na porta e na rota; mesmas recusas, cota, filtro de senhas e chaves e auditoria de `POST /documentos`.

| Campo | Regra |
|---|---|
| `canal` | id de canal do espaço IA. Em `substitui`, tem de ser o canal atual da nota, conferido na transação com a nota travada; a nota nunca muda de canal |
| `titulo`, `texto`, `descricao` | descrição obrigatória após `trim`, sem quebra de linha, até 160 bytes UTF-8, com o mesmo filtro de senhas do título; o texto é validado já com a linha `Tipo:` |
| `tipo` | `decisao`, `solucao`, `medicao` ou `fato`; entra como primeira linha `Tipo: Decisão`. No banco a nota nova é `registro`; a substituída mantém o tipo |
| `fontes` | até 20 `{id, revisao}`; vazia é aceita. Fonte invisível, com senha protegida (`com_senha`, na revisão citada ou na atual) ou com a revisão expurgada responde igual a inexistente |
| `substitui` | opcional, `{id, base}`: nova revisão dessa nota, com o conflito 409 de sempre. A IA só substitui o que ela já pode editar |
| `nova` | sem `substitui` e sem `nova: true`, título com `similarity` ≥ 0,6 (minúsculo, sem acento) com outra nota ativa e visível do espaço IA devolve 409 com até 3 candidatas e nada é gravado |

- A procura de parecidas e a criação são serializadas entre chamadas de `guardar`, na mesma transação.
- Tudo na mesma transação: revisão, descrição e fontes. A nota nasce e volta a "não revisado".
- Tabela `fontes (documento_id, revisao, fonte_id, fonte_revisao)`: as fontes são da revisão, imutáveis como ela. Editar pela tela mantém as da revisão anterior; restaurar traz as da restaurada.
- Expurgar uma revisão apaga, por gatilho, os vínculos que saem dela e os que apontam para ela, inclusive com `guardar` ao mesmo tempo.
- No MCP: ferramenta `guardar` com `readOnlyHint: false`, POST em JSON, validação de objeto, booleano e enumeração. O 409 chega como erro legível com as candidatas ou a revisão atual. A descrição diz para gravar só quando o usuário pedir. `lembrar` ganha `canal`.

## Fonte que mudou
- `lembrar` e `abrir` avisam na nota: "Fonte mudou: [12] Título r3 → r5. Confira." Só com fontes visíveis para quem pede e, para IA, sem senha protegida; as outras não são citadas nem contadas.
- `GET /documentos/{id}` devolve `fontes: [{id, titulo, revisao, atual}]`, só as visíveis. No contexto da página, a lista "Fontes" liga para cada uma com `?v=`, com o texto "mudou desde então" quando for o caso.
- Fonte arquivada continua listada; canal ou grupo apagado, não.

## Fora
- Conferir se o texto guardado é fiel à fonte. Fontes externas (URL). Filtro por grupo. Trocar o Cérebro pelo Lastro na escrita.
