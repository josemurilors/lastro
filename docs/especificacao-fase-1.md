# Lastro: especificação da Fase 1

Documentação e memória para pessoas e IAs, em computador pessoal ou servidor. Substitui o chat usado como documentação: documentos com autoria, diff, restauração, cofre e auditoria. Sem IA e sem terminal.
O projeto será público e open source: nada de nome de instituição, host, IP, login ou caminho pessoal em código, teste, exemplo ou commit.

## Perfis de instalação
Mesmo código, mesmo Compose e mesmo banco; muda só o `.env`. Não criar segundo banco nem segundo binário.

| | Pessoal | Servidor |
|---|---|---|
| Endereço | `https://lastro.localhost`, só loopback | host próprio na LAN/VPN |
| Entrada | conta local | LDAP + conta local para emergência |
| Cofre | opcional (perfil `cofre` do Compose) | ligado |

Sem cofre, as rotas de segredos respondem 503 e o resto funciona.

## Decisões
- 1 VM, Docker Compose, backend só em Rust (Axum), front React/Vite servido pela API.
- Redes: `edge` (caddy, api), `internal` com `internal: true` (api, postgres, openbao), `ai_egress` (reservada, comentada até a Fase 2).
- `edge` não pode ser `internal: true`: a API precisa alcançar o LDAPS do AD. Na VM, o firewall do host limita essa saída ao AD.
- Na Fase 2 o `ai-worker` fica SÓ em `ai_egress` e busca trabalho já sanitizado na API. Nunca entra em `internal`, onde alcançaria o cofre.
- OpenBao 2.7 não traz LDAP no binário, e a rede `internal` não alcança o AD. A API usa AppRole com política mínima e confere o grupo de cada senha. Risco aceito: API invadida lê o cofre.
- Auto-unseal com seal `static` e chave de 32 bytes em arquivo. Testado em 2.7.4: reabre sozinho após reinício; sem a chave não inicia. Chave de recuperação NÃO substitui a chave de unseal.
- A conta de emergência funciona com o AD fora do ar, inclusive para revelar senhas.
- O login da conta local não pode existir no AD: com o mesmo login, a pessoa do AD não consegue entrar.

## Entrega 1: estrutura
```
docker-compose.yml  Caddyfile  Dockerfile  .dockerignore  .gitignore  .env.example  README.md
Cargo.toml          workspace
crates/api          crate lastro-api, binário `lastro`: subcomandos `servir` e `migrar`; GET /healthz; estáticos do front com fallback para index.html
crates/core         biblioteca: diff, wikilinks e sanitizador
crates/vault        biblioteca: cliente OpenBao
web/                Vite + React + TypeScript; por enquanto uma página com o nome do sistema
migrations/0001_init.sql
infra/postgres/00-papeis.sh   infra/openbao/config.hcl   infra/openbao/politica-api.hcl
infra/preparar.sh             gera segredos locais em ./segredos (0700, fora do git), sem sobrescrever os existentes
infra/iniciar-cofre.sh        init, kv v2 em `segredos/`, approle, política, grava role_id/secret_id, revoga o token root
testes/banco.sh               roda os testes do banco em contêiner descartável
```
`core` colide com o crate `core` do Rust: nome do pacote `lastro-core`, pasta `crates/core`. Idem `lastro-vault`.

### Compose
- Serviços: caddy, api, migrar (execução única, mesma imagem), postgres, openbao. Imagens com versão fixa, nunca `latest`; openbao 2.7.4.
- Só o caddy publica portas, em `${ENDERECO_BIND:-127.0.0.1}`. Porta publicada pelo Docker passa por cima do ufw, por isso o IP explícito.
- api depende de `migrar` concluído e postgres saudável. Healthcheck em postgres, openbao e api. A API sobe mesmo com o cofre fora do ar.
- api: usuário não root, `read_only`, `cap_drop: ALL`, `no-new-privileges`. Aplicar aos demais o que a imagem suportar.
- Senhas e chaves por `secrets:` de arquivo, nunca em variável de ambiente nem no `.env`.
- Conferir na documentação da imagem do Postgres o caminho do volume (mudou na versão 18).
- LDAP opcional: sem `LDAP_URL`, só a conta de emergência entra. Não criar usuário falso no binário.

### Auditoria do OpenBao
Dispositivo `file` declarado no `config.hcl`, em volume próprio (`bao_auditoria`), sem `log_raw`. É o único registro de quem lê o cofre sem passar pela API. O OpenBao para de responder se não conseguir gravar: prever rotação e citar no README.

### Caddy
- `tls internal`, host `${LASTRO_HOST:-lastro.localhost}`; recusa IP fora de `${REDES_PERMITIDAS}` (padrão: faixas privadas e loopback).
- Cabeçalhos: CSP sem `unsafe-inline` em script, `frame-ancestors 'none'`, nosniff, `Referrer-Policy: no-referrer`, HSTS.
- Bloco comentado para o subdomínio do terminal (Fase 3).

### Dockerfile
Estágios: web (Node LTS, `npm ci`) → rust (com cache de dependências, `--locked`) → final mínimo com CA certificates, binário, front e migrations embutidas. `Cargo.lock` e `package-lock.json` versionados.

## Entrega 2: `migrations/0001_init.sql`
Papéis (criados por `00-papeis.sh`, não pela migration): `lastro_dono` (dono do banco, roda migrations, não superusuário), `lastro_app` (API), `lastro_copia` (`pg_read_all_data`, para backup).

- `usuarios`: id, guid_ad uuid único (nulo só na conta local), login, nome, tipo `pessoa|local`, ativo, desativado_em, criado_em. Login único sem diferenciar caixa SÓ entre ativos: um login reaproveitado por outra pessoa vira outro usuário, com outro guid_ad, e não herda a autoria antiga.
- `documentos`: id, canal (o espaço `humano|ia` é do grupo do canal: ver `docs/espacos.md`), tipo `registro|doc|runbook`, titulo e busca (cópias da revisão atual), revisao_atual (padrão 0), liberado_ia (padrão false), estado_revisao `nao_revisado|revisado`, criado_por, criado_em, arquivado_em. Documento no espaço IA nasce `nao_revisado`; movê-lo para o Humano o marca `revisado`, e voltar desfaz.
- `revisoes`: id, documento_id, numero, base_numero, autor_id, titulo, conteudo, resumo, linhas_mais, linhas_menos, restaurada_de, sal (aleatório, gerado no banco), hash (sha256 da serialização canônica de sal, documento, número, autor, título, conteúdo e resumo, calculado no banco), criada_em, expurgada_em. Único (documento_id, numero); numero = base_numero + 1.
- `links`: origem_id, texto_alvo, destino_id nulo quando o alvo não existe.
- `segredos`: id opaco (8 caracteres aleatórios), rotulo, tipo, caminho_cofre, grupo_leitura, impressoes `bytea[]` com índice GIN, criado_por, alterado_por, trocado_em. Nunca o valor. As impressões antigas ficam: senha antiga em texto também é vazamento.
- `auditoria`: seq, quando, ator_id nulo, acao, objeto, detalhes jsonb, hash_anterior, hash.

Regras garantidas pelo banco:
1. Trigger ao inserir revisão atualiza o documento SÓ se `revisao_atual = base_numero`; senão erro com SQLSTATE `DT409`. O mesmo trigger atualiza título e busca (português + unaccent) e grava a auditoria (`documento.criado|editado|restaurado`) com o hash da revisão nos detalhes, para que alterar uma revisão antiga direto no banco seja detectável.
2. `lastro_app` não tem UPDATE nem DELETE em `revisoes`, `documentos` e `auditoria`, nem INSERT direto em `auditoria`. Arquivar é a função `arquivar_documento(doc, ator, arquivar)`, que audita.
3. `auditar(ator, acao, objeto, detalhes)`: única forma de gravar auditoria. Usa trava consultiva de transação, seq = último + 1, hash = sha256 de serialização canônica com hash_anterior. Horário em UTC com formato fixo, para o hash não depender do fuso da sessão.
4. UPDATE, DELETE e TRUNCATE em `auditoria` são barrados por trigger até para `lastro_dono`.
5. `verificar_auditoria()` devolve o primeiro seq quebrado, ou nada. `verificar_revisoes()` devolve as revisões cujo conteúdo, hash ou registro na auditoria não batem; expurgada só é válida se houver o evento de expurgo que a cobre.
6. `expurgar_revisoes(doc, de, ate, ator, motivo)`: só `lastro_dono`; recusa a revisão atual; troca título, conteúdo e resumo por `[expurgado]`, apaga o sal e mantém o hash; audita. Sem o sal, o hash que ficou na auditoria não serve para adivinhar a senha expurgada.
7. Criar ou trocar segredo audita por trigger, sem impressões nos detalhes.
8. Usuário nunca é apagado: DELETE e TRUNCATE em `usuarios` barrados por trigger até para `lastro_dono`, e toda FK para `usuarios` é `ON DELETE RESTRICT`. `definir_usuario_ativo(usuario, ativo, motivo)` muda `ativo` e `desativado_em` e audita; `lastro_app` não altera essas colunas direto. Usuário inativo não pode ser autor de revisão nova.
9. Funções SECURITY DEFINER com `search_path` fixo e EXECUTE revogado de PUBLIC.

`testes/banco.sh` cobre as 9 regras, mais: duas transações simultâneas com a mesma base (uma passa, outra recebe DT409); auditoria concorrente mantém a cadeia; fusos diferentes não quebram a verificação; adulteração feita por superusuário com triggers desligados é detectada.

## Usuário desativado
- Documentos, revisões, feed e auditoria continuam intactos e com o nome do autor.
- Todo lugar que mostra autor recebe `{nome, login, ativo}` da API e exibe `Nome (desativado)`, em texto, não só em cor. O estado é o atual, então vale também para revisões antigas. Se a conta for reativada, o rótulo some.
- Os documentos continuam editáveis pela equipe.
- A API confere os usuários no AD a cada 5 minutos, pelo `guid_ad`, com uma conta de serviço só de leitura. Conta desabilitada ou inexistente vira inativa e perde as sessões abertas. AD fora do ar ou consulta com erro NÃO desativa ninguém.
- Sair do grupo de acesso tira o acesso, mas não marca como desativado.
- Ao desativar, a tela de administração lista as senhas que a pessoa revelou, para troca.

## Critérios de aceite da infraestrutura
1. `infra/preparar.sh && docker compose up -d --build` sobe tudo a partir do zero; `infra/iniciar-cofre.sh` funciona e rodar de novo não estraga nada.
2. `curl -k https://lastro.localhost/healthz` responde e a página abre.
3. `testes/banco.sh`, `cargo fmt --check`, `cargo clippy -- -D warnings` e `cargo test` passam.
4. Postgres e OpenBao não têm porta no host nem saída para a internet; o caddy não alcança nenhum dos dois.
5. Após `docker compose restart openbao`, o cofre abre sozinho.
6. Nenhum segredo em arquivo versionável, em `docker inspect` ou nos logs.

## Endpoints
Tudo em `/api`, JSON, cookie `__Host-` HttpOnly/Secure/SameSite=Strict. Escrita exige o cabeçalho `x-csrf`. Autor vem sempre da sessão, nunca do corpo.

| Método e rota | Função | Respostas de erro próprias |
|---|---|---|
| POST `/sessao` | login LDAP | 401, 429, 503 AD fora do ar |
| POST `/sessao/local` | conta local (Argon2id), alerta na auditoria | 401, 429 |
| GET `/sessao` | quem sou, grupos, csrf | 401 |
| POST `/sessao/confirmar` | repete a senha para revelar segredos por 10 min | 401, 429 |
| POST `/sessao/senha` | `{atual, nova}`: troca a senha da conta local; nova com 12 ou mais caracteres e diferente da atual; encerra as outras sessões da conta | 401, 403 sem CSRF, 422 (`campo` `atual` ou `nova`; conta do AD), 429 |
| DELETE `/sessao` | sair | |
| GET `/feed?antes=&limite=` | revisões e trocas de senha, da mais nova para a mais antiga | |
| GET `/documentos?q=&tipo=` | listar e buscar | |
| POST `/documentos` | criar registro, doc ou runbook, com a revisão 1 | 422 parece conter senha |
| GET `/documentos/{id}` | revisão atual | 404 |
| POST `/documentos/{id}/revisoes` | editar, enviando `base_numero` | 409 com a versão atual, 422 |
| GET `/documentos/{id}/revisoes` | histórico | 404 |
| GET `/documentos/{id}/revisoes/{n}` | uma revisão | 404 |
| GET `/documentos/{id}/diff?de=&ate=` | blocos de linhas e palavras | 404 |
| POST `/documentos/{id}/restaurar` | cria revisão nova a partir de `numero`, com `base_numero` | 409, 422 |
| PUT `/documentos/{id}/arquivado` | arquivar ou reativar | 404 |
| GET `/segredos` | rótulos e tipos, nunca valores | |
| POST `/segredos` | guardar no cofre, devolve o placeholder | 403, 503 |
| PUT `/segredos/{id}/valor` | trocar | 403, 503 |
| POST `/segredos/{id}/revelar` | audita, confirma a gravação e só então lê o cofre; `no-store` | 403, 428 confirmar senha, 503 |
| GET `/auditoria?antes=&acao=` | só administradores | 403 |
| GET `/usuarios` | pessoas, estado e, para administradores, segredos revelados por quem foi desativado | 403 |

Regras para a implementação:
- Conta local (única; no servidor é a de emergência): hash Argon2id em arquivo de segredo, gerado por subcomando que lê a senha sem eco. A senha trocada pelo painel fica no banco (`senha_local`, migração 0003, só o hash), presa ao SHA-256 do arquivo: arquivo refeito volta a valer e a senha do banco deixa de servir. Se a consulta ao banco falhar, a entrada é recusada. Entrada e confirmação usam a senha vigente; a troca conta no mesmo limite de tentativas e é auditada como `senha.trocada`, sem valores. Sessões em memória: reiniciar a API desconecta todos, aceito.
- `estado_revisao` só tem significado no espaço IA; em `humano` a API não o devolve. Funções para `liberado_ia` e `estado_revisao` ficam para a Fase 2.
- A CSP bloqueia `<style>` injetado; o CodeMirror precisa de nonce ou solução equivalente, sem abrir `unsafe-inline` em script.
- LDAP: LDAPS com verificação de certificado obrigatória e CA configurável por arquivo; nunca desligar a verificação. Senha vazia recusada antes do bind. Filtro com escape. Grupos aninhados pela regra 1.2.840.113556.1.4.1941.
- Sanitizador: separador é todo caractere não alfanumérico. Comparar também sequências de até 8 tokens vizinhos com os separadores originais; sem isso, `Ab:12=xy` se parte e nunca casa. Apara as pontas e normaliza a caixa nos dois lados. Senha com menos de 8 caracteres não gera impressão: a tela avisa que o filtro não a protege.
- O filtro não pode virar oráculo: um texto de 500 KB testa dezenas de milhares de palpites de uma vez. Cada recusa por senha é auditada (`texto.barrado`, com o ator e o campo, sem o texto e sem dizer qual segredo) e, depois de 5 recusas em 15 minutos, a pessoa recebe 429 em toda escrita que passe pelo filtro.
- Ao cadastrar ou trocar uma senha, procurar o valor nas revisões já gravadas, inclusive antigas, e devolver em `encontrada_em` os documentos e números. Sem isso o filtro só protege o que for escrito depois. A resposta não repete a senha.
- Placeholder: `{{secret:<id>}}`.
- A chave do HMAC fica em arquivo de segredo, nunca no banco.
- Trocar senha: grava a impressão nova primeiro, depois o cofre. Uma falha no meio só deixa uma impressão a mais.
- Login que falhou: não registrar o texto digitado se não for usuário conhecido (pode ser uma senha no campo errado).
