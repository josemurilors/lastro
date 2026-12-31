# API, tokens e IAs

## Rotas

Tudo em `/api`, JSON, cookie de sessão (`__Host-` com HTTPS) e cabeçalho `x-csrf` nas escritas (menos nas quatro rotas que abrem sessão).

| Método e rota | Função |
| --- | --- |
| `POST /sessao`, `/sessao/local` | entrar pelo AD ou pela conta local |
| `GET`, `DELETE /sessao`; `POST /sessao/confirmar`, `/sessao/senha` | quem sou, sair, confirmar senha, trocar a senha local |
| `GET /config` | público: se há AD e cofre, se é sem login e se falta a primeira conta |
| `POST /primeiro-acesso`, `/sessao/aberta` | criar a primeira conta; abrir sessão no modo `none` |
| `/canais`, `/categorias`; `GET /canais/{id}/informacoes` | listar (só o visível), administrar, ler um canal |
| `POST /categorias` com `pai_id`; `DELETE /categorias/{id}` | criar subgrupo (`grupo_leitura: null`); apagar grupo e subgrupos (204; 404, 403, 428 sem senha confirmada, 422 com canal que quem pede não gerencia) |
| `GET`, `POST /documentos`; `GET /documentos/{id}` | buscar, criar (com `canal_id`), ler. Com `q`, os 20 primeiros trazem `trecho` (U+0001 e U+0002 cercam os termos) e `secao: {titulo, ancora}`; menos para IA, que usa `lembrar`. Ler um documento traz também as [`fontes`](fontes.md) visíveis |
| `…/{id}/revisoes`, `/diff`, `/restaurar`, `/arquivado`, `/canal` | editar, histórico, comparar, restaurar, arquivar, mover |
| `GET /memoria/mapa`, `/memoria/abrir`; `POST /memoria/lembrar` | [memória para IAs](memoria.md): mapa, abrir uma nota e buscar por trecho |
| `POST /memoria/guardar` | [guardar](memoria.md#guardar) uma nota com fontes; só token de IA |
| `POST /anexos`; `GET`, `DELETE /anexos/{id}` | enviar, ler e apagar imagem |
| `POST /importacoes`; `GET`, `DELETE /importacoes/{id}`; `POST /importacoes/{id}/aplicar` | [importar livro](importar-livros.md#rotas): enviar, ver a prévia, cancelar e gravar. Só administrador, pela tela |
| `/segredos`, `/segredos/{id}/valor`, `/revelar` | cofre |
| `GET /feed`, `/usuarios`, `/auditoria` | novidades, pessoas, auditoria (poder `auditoria`) |
| `/auditoria/{pessoas,sistema,integridade,csv}` | filtros, estado, cadeia e CSV da tela Registros |
| `GET /avisos`, `/ad/grupos/{id}` | avisos de administração e grupo do AD |
| `/contas`, `/equipes`, `/papeis`, `…/acessos`, `/segredos/{id}/reveladores` | permissões |
| `/tokens`, `/sessoes`; `/ia`, `/ia/chaves`, `/ia/{id}`, `/ia/{id}/arquivar` | tokens, sessões e identidades de IA (só pela tela) |

Com `Authorization: Bearer` (sem cookie nem `x-csrf`) valem só as rotas de ler (`/documentos…`, `/canais`, `/canais/{id}/informacoes`, `/anexos/{id}`, `/feed`, `/memoria/…`) e de escrever página; `/canais` e `/categorias` para escrita, só com token de IA.

Detalhes e códigos de erro: [especificação](especificacao-fase-1.md).

## Tokens e IAs

Em **Configurações** (lateral): **Tokens**, **Sessões** e, para quem tem o poder de cuidar das IAs, **IA**.

```bash
curl -H "Authorization: Bearer $LASTRO_TOKEN" http://localhost/api/documentos
```

- O token aparece uma vez, só o hash é guardado, vale 90 dias (até 1 ano) e só é aceito no cabeçalho.
- **De uma pessoa:** escopos `humanos:ler`, `humanos:escrever`, `ia:ler`, `ia:escrever` (escrever inclui ler). Vale o menor entre o escopo e o que a pessoa pode naquele momento.
- **De uma IA:** conta própria. Organiza e escreve no espaço IA; no espaço Humanos nunca escreve, e só lê com a chave ligada (canais abertos e os marcados). Até 20 grupos, 200 canais e 60 escritas por hora (ajuste em `PUT /api/ia/{id}`). Ao criar grupo ou canal de nome parecido a API responde 409 com a lista; `mesmo_assim: true` cria.
- Nenhum token mostra ou cria senha, muda permissão, cria token, nem lê pessoas ou auditoria. Cada escrita vai para a auditoria com o nome do token. Limite de 300 pedidos por minuto. `POST /memoria/lembrar` conta como leitura.
- **Sem login (`none`)**, um programa deste computador continua podendo agir como a pessoa.
