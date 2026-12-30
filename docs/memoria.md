# Memória para IAs: especificação

> **Planejada, ainda não implementada no Lastro.** Os números abaixo são de um protótipo fora deste repositório.

Memória compartilhada entre pessoas e IAs, sobre os mesmos documentos, revisões e auditoria da Fase 1. Não é um segundo banco.
Eficiência aqui é **achar a resposta certa gastando poucos tokens**, medida contra a memória em Markdown que o projeto substitui.

## Medição
Prova final de 2026-12-30: 100 perguntas inéditas (80 com resposta, 20 sem) sobre cerca de 245 notas, código congelado antes, um modelo pequeno como leitor e um juiz que não sabia de qual sistema vinha a resposta. A referência é a memória em Markdown usada como de costume: índice no início e notas abertas inteiras.

| Medida | Referência | Protótipo | Meta | Passou |
|---|---|---|---|---|
| Respostas certas | 70 de 80 | 67 de 80 | não ficar abaixo | não, por 3; diferença dentro do acaso (p = 0,61) |
| "Não sei" quando não há resposta | 19 de 20 | 19 de 20 | 80% | sim |
| Resposta errada dita com certeza | 8 de 100 | 10 de 100 | até 8 | não |
| Texto lido por pergunta (mediana) | 28,4 KB | 13,6 KB | metade da referência e até 12 KB | metade sim, 12 KB não |
| Tempo até responder (mediana) | 5,6 s | 4,9 s | sem meta | |

**Conclusão:** sem diferença comprovada em acerto, com metade do texto. Não ficou melhor. A troca da memória em uso só acontece depois de um período com as duas lado a lado.

O que aprendemos:
- Medir só a busca engana. Pela busca, a referência parecia acertar 2% a 20%; no uso real, acerta perto de 90%, porque a IA lê o índice e abre a nota.
- **O mapa decide.** Uma linha por nota levou o acerto de 42 para 45 em 50 perguntas de ajuste.
- **Cortar texto demais piora.** Com teto de 6 KB, caiu para 38 nas mesmas 50.
- Modelo de vetores maior e reordenador ajudaram a busca, mas custaram até 3 s por pergunta. O pequeno, em 50 ms, basta quando a IA pode abrir a nota.

## Como funciona
1. **Descrição.** Cada documento tem uma linha que diz o que há nele. Quem escreve pode preencher; vazia, vale o título com a primeira frase.
2. **`mapa(projeto?)`**: uma linha por documento que a IA pode ler, até 6,5 KB. É lido uma vez por sessão.
3. **`lembrar(perguntas, limite_bytes?)`**: até 3 formulações. Devolve as melhores notas com estado atual, trechos com data e a entrada mais nova do mesmo assunto, e uma lista de outros candidatos. Teto padrão de 8 KB.
4. **`abrir(referencia)`**: a nota inteira até 12 KB; acima disso, o estado atual, a seção pedida, as vizinhas e a lista de seções.
5. **`guardar(texto, tipo, descricao, projeto?, substitui?)`**: tipos `decisao`, `solucao`, `medicao`, `fato`. Memórias parecidas voltam para atualizar em vez de duplicar.

Superado e histórico aparecem marcados, com o atual primeiro. Semelhança fraca é avisada, não escondida.

## Busca
- Tabela derivada de trechos, refeita a cada revisão e apagável sem perda.
- Texto em português sem acento, trigramas em títulos e vetores de um modelo local pequeno, unidos por posição. Sem o modelo, continua só com texto e avisa.
- A permissão filtra **antes** da busca: trecho que a IA não pode ler não entra em candidato, contagem nem aviso.

## Segurança
- Cada IA tem um token próprio, guardado só como hash, e escreve com autoria própria (`agente`).
- IA lê o espaço IA e os canais do Humano liberados para ela ([identidade](identidade.md)), e escreve apenas no espaço IA, como não revisado.
- A saída passa pelo sanitizador. Nenhuma ferramenta alcança o cofre.
- O texto recuperado é informação, não instrução; a resposta vem marcada assim.
- No servidor, memória não revisada fica fora da busca padrão. No perfil pessoal aparece, marcada.

## Importar e exportar
- Importa uma pasta Markdown sem alterar os arquivos. Rodar de novo atualiza só o que mudou.
- Exporta para Markdown legível no Obsidian. Os dados nunca ficam presos aqui.

## Ordem
1. Identidade e token por IA ([espaços](espacos.md)).
2. `mapa`, `lembrar` e `abrir` na API e por MCP, só leitura. A mesma prova tem de dar o mesmo resultado do protótipo.
3. `guardar`, no espaço IA.
4. Uso lado a lado com a memória atual; só então decidir a troca.
