<div align="center">

# Lastro

*Documentação e memória para pessoas e IAs, no seu computador ou no seu servidor.*

</div>

<p align="center">
  <img src="https://img.shields.io/badge/status-em_desenvolvimento-yellow" alt="Status: em desenvolvimento">
  <img src="https://img.shields.io/badge/licen%C3%A7a-MIT-blue" alt="Licença MIT">
  <img src="https://img.shields.io/badge/stack-Rust_%7C_PostgreSQL_%7C_OpenBao-blueviolet" alt="Stack: Rust, PostgreSQL e OpenBao">
</p>

> **Em desenvolvimento. Não use com dados reais.** A entrada por AD nunca foi testada contra um AD de verdade, e a cópia de segurança só foi testada com destino local. Uma migração não tem volta: faça uma cópia antes de atualizar.

| | |
| --- | --- |
| **Versão** | 0.1.0 |
| **Estado** | API, telas, permissões, registros e cópia cifrada prontos; interface nova e memória para IAs ainda não |
| **Contexto** | Documentação com histórico e cofre de senhas, em instalação própria |
| **Alvo** | Computador pessoal ou servidor em rede local ou VPN |

## Sumário

[Início rápido](#início-rápido) · [Objetivo](#1-objetivo) · [Perfis](#2-perfis-de-instalação) · [Arquitetura](#3-arquitetura) · [Estrutura](#4-estrutura-do-repositório) · [Regras](#5-regras-garantidas) · [Cópia](#cópia-de-segurança) · [API](#6-api) · [Segurança](#7-segurança-e-limites) · [Testes](#8-testes) · [Critérios](#9-critérios-de-aceite) · [Falhas de segurança](#10-como-relatar-uma-falha-de-segurança) · [Licença](#11-autor-e-licença)

## Início rápido

Requisitos: Docker com Compose, `openssl` e as portas 80 e 443 livres.

```bash
infra/instalar.sh   # prepara os segredos, constrói e sobe tudo
```

Numa instalação nova, abra `http://localhost` e preencha **Criar sua conta**: é a primeira conta, já Administrador. Não há certificado nem `.env` para editar.

Numa instalação que já existe (há `.env` ou `segredos/`), o script não muda o `.env` nem o endereço, mas **reconstrói a imagem e recria os contêineres**: faça uma cópia antes. O padrão continua `https://lastro.localhost`, com o certificado da autoridade local do Caddy (o navegador avisa na primeira vez, e o `curl` pede `-k`).

`infra/conta-local.sh <login>` cria a conta local de emergência pelo terminal e serve para recuperar o acesso. Os comandos `infra/pacote.sh` que gravam conteúdo precisam dela.

## Como se entra

| Variável no `.env` | Valores | Sem valor |
| --- | --- | --- |
| `AUTH_MODE` | `local`, `ldap` (AD e conta de emergência), `both`, `none` (sem login) | `local`; com `LDAP_URL`, `both` |
| `LASTRO_TLS` | `sim` (HTTPS) ou `nao` (HTTP) | `sim` |
| `LASTRO_IMAGEM` | etiqueta da imagem, para uma segunda instalação na mesma máquina | `lastro:0.1.0` |

`none` e `LASTRO_TLS=nao` só sobem com `ENDERECO_BIND` em `127.0.0.1` ou `::1` **e** `LASTRO_HOST` igual a `localhost` ou `*.localhost`. VPN não conta como este computador. Para mudar, edite o `.env` e rode `docker compose up -d`.

**Primeiro acesso.** Sem nenhuma conta (e sem AD), o endereço abre **Criar sua conta**. Fora deste computador a tela pede também o código de instalação, que só aparece em `docker compose logs api` e muda a cada reinício. Criada a conta, a rota deixa de existir.

**Sem login (`none`).** A página abre já como o Administrador local mais antigo. Mostrar senha e mudar permissão continuam pedindo a senha da conta. **Qualquer programa deste computador, inclusive uma IA, pode agir como você**, e ler e escrever tudo o que você lê e escreve.

## 1. Objetivo

Guardar documentação de um jeito que dê para saber quem mudou o quê, comparar e voltar atrás, sem que senhas acabem escritas no meio do texto.

- Grupos e canais, como num chat: cada informação é um documento, a mais nova embaixo.
- Editor em blocos (Texto, Campos, Senha, Código) guardado como Markdown.
- Documentos com autoria, diff por linha e palavra, restauração e links `[[assim]]`.
- Cofre de senhas no OpenBao; o banco guarda só rótulo e impressões.
- Auditoria encadeada por hash, com a tela **Registros** para quem tem o poder `auditoria` ([detalhes](docs/registros.md)).
- Grupo ou canal restrito não aparece para quem está fora dele (lista, busca, novidades e endereço direto respondem como se não existisse). O acesso é dado a pessoas e equipes (Ver, Escrever, Gerenciar); canal restrito dentro de grupo restrito exige os dois. Só a conta de emergência vê tudo ([permissões](docs/permissoes.md)).
- Cópia de segurança diária cifrada, com restauração.
- Troca de senha da conta local pelo painel.
- Aviso quando o servidor demora, sem perder o texto.

**Não faz hoje:** chamada a modelos de IA, sincronização entre instalações.

**O que vem a seguir.** Nada desta lista está pronto para uso:

| Item | Especificação | Estado |
| --- | --- | --- |
| Interface de documentação no lugar do jeito de chat | [docs/leitura.md](docs/leitura.md) | especificado |
| Tokens, identidade das IAs, sessões e exportar tudo | [docs/identidade.md](docs/identidade.md) | especificado (entrada sem AD nem certificado já pronta) |
| Imagens nas páginas | [docs/anexos.md](docs/anexos.md) | especificado |
| Identidade própria para cada IA | [docs/espacos.md](docs/espacos.md) | especificado |
| Memória para IAs | [docs/memoria.md](docs/memoria.md) | especificado; em medição num protótipo fora deste repositório |

## 2. Perfis de instalação

O código, o Compose e o banco são os mesmos; muda o `.env` (veja [.env.example](.env.example)).

| | Pessoal | Servidor |
| --- | --- | --- |
| Endereço | `http://localhost` (instalação nova), só loopback | `ENDERECO_BIND` e `LASTRO_HOST` da sua rede |
| Entrada | conta local, ou sem login (`AUTH_MODE=none`) | AD por LDAPS (`LDAP_*`) e conta local de emergência |
| Cofre | opcional | ligado |

**O login da conta local não pode existir no AD.** Com o mesmo login, a pessoa do AD não consegue entrar.

**Senha da conta local:** troque pelo painel, em **Trocar senha** (ao lado de Sair). As outras sessões da conta caem. O banco guarda só o hash, e ele vale enquanto `segredos/conta_local` for o mesmo arquivo. **Esqueceu a senha?** Rode `infra/conta-local.sh <login>`: o arquivo novo volta a valer.

**Cofre:** ponha `COMPOSE_PROFILES=cofre` no `.env`, rode `docker compose up -d` e, uma vez, `infra/iniciar-cofre.sh`. Sem ele, as rotas de segredos respondem 503 e o resto funciona. Com o perfil fora do `.env`, o `docker compose down` não alcança o contêiner do cofre: use `--profile cofre`.

**AD:** além das variáveis, ponha a senha da conta de leitura em `segredos/senha_ldap` e a CA do domínio (PEM) em `segredos/ldap_ca`. A API confere as contas a cada 5 minutos; AD fora do ar não desativa ninguém.

**Imagens:** `ANEXO_MAX_MB` limita cada imagem em MiB (padrão 10, máximo 64).
`ANEXOS_TOTAL_MB` limita o armazenamento em MiB (padrão 5000).

## 3. Arquitetura

```mermaid
flowchart LR
  navegador -->|443| caddy
  subgraph edge
    caddy --> api
  end
  subgraph internal [internal, sem saída]
    api --> postgres
    api -.-> openbao
    migrar --> postgres
  end
```

O OpenBao só existe no perfil `cofre`.

| Área | Escolha | Papel |
| --- | --- | --- |
| API | Rust, Axum, SQLx | regras, sessão e acesso ao cofre |
| Front | React, Vite, TypeScript | telas; `react-markdown` sem HTML cru, sem biblioteca de componentes |
| Banco | PostgreSQL 18 | dados e as regras que não podem ser contornadas |
| Cofre | OpenBao 2.7 | valores das senhas |
| Borda | Caddy 2 | HTTPS, cabeçalhos e filtro por rede |

## 4. Estrutura do repositório

```text
crates/       api (HTTP), core (diff, wikilinks, filtro de senhas), vault (cliente do cofre)
web/          front (src, testes de unidade em testes/, roteiro do navegador em e2e/)
migrations/   esquema e regras do banco
infra/        preparação, conta local, cofre, cópia, papéis do Postgres
testes/       banco, cofre, API, telas, cópia e roteiro curl
docs/         especificações, inclusive do que ainda não existe
```

## 5. Regras garantidas

- Edição em cima de versão velha é recusada com 409 e devolve a versão atual.
- O autor vem sempre da sessão; usuário nunca é apagado, só desativado.
- Dois espaços: **Humano** (o que as pessoas escrevem) e **IA** (o que as IAs escrevem). O espaço IA só existe para quem tem o poder `espaco_ia` (administradores), não tem "quem vê" e marca tudo como "não revisado" até alguém mover para o Humano ([detalhes](docs/espacos.md)). Ao atualizar uma instalação antiga, a migração leva os canais `hermes` para o espaço IA e **tira o "quem vê"** dos que eram restritos: passam a ser só dos administradores. As IAs ainda não escrevem nele.
- Conteúdo entra e sai em pastas de Markdown, sem levar senha nem permissão: `infra/pacote.sh` ([formato](docs/pacote.md)).
- Mudança de permissão mostra antes quem ganha e quem perde acesso. Grupo do AD só vale depois que um administrador confirma qual é.
- `||valor||` no texto vai para o cofre e vira `{{secret:id}}` antes de chegar ao banco; sem cofre, nada é salvo. Vale fora de bloco de código: `a || b || c` numa linha guarda `b`, e a caixa mostra isso antes de enviar.
- A API não altera nem apaga revisões ou auditoria; `verificar_auditoria()` e `verificar_revisoes()` acusam adulteração.
- Senha cadastrada é barrada em texto, título e resumo. Cada recusa é auditada e, após 5 em 15 minutos, a pessoa recebe 429 nas escritas.
- Ao cadastrar ou trocar uma senha, a resposta lista em `encontrada_em` onde ela já está escrita.
- Revelar exige estar entre quem pode revelar aquela senha, confirmar a própria senha e gravar a auditoria antes.

## Cópia de segurança

Banco e cofre, cifrados pelo `rclone crypt` antes de sair da máquina ([contrato](docs/copia.md)). Precisa de `rclone` (testado com 1.76) e da instalação de pé.

```bash
infra/copia.sh preparar meu-remoto:lastro   # remoto do seu rclone.conf, ou uma pasta local
infra/copia.sh kit       # mostra o kit; guarde fora da máquina e confirme
infra/copia.sh agora     # copia, baixa de volta e confere
infra/copia.sh agendar   # timer diário do systemd (usuário); `desligar` desfaz
infra/copia.sh estado    # falha se a última cópia boa tem mais de 48 h
```

- O remoto é configurado por você (`rclone config`); o script não altera o `rclone.conf`.
- `.env` é o lugar de `COMPOSE_PROFILES` e afins: o timer não vê variáveis do seu terminal.
- **Cofre já existente:** rode `infra/iniciar-cofre.sh` de novo para criar a credencial que só lê o snapshot. Ele usa `segredos/chave_recuperacao` e, por alguns segundos, religa o cofre aceitando geração de token root.
- Retenção: 7 diárias, 4 semanais, 12 mensais, só depois de uma cópia nova conferida.
- Uma máquina sem sessão aberta só roda o timer com `loginctl enable-linger`.

**Restaurar**, numa instalação vazia (máquina nova, ou `docker compose --profile cofre down -v` e `rm -rf segredos`, que **apagam tudo**):

```bash
infra/preparar.sh
echo COMPOSE_PROFILES=cofre >> .env    # se a instalação tinha cofre
docker compose build
infra/copia.sh restaurar ultima        # ou a data; cole o kit e termine com linha vazia
infra/conta-local.sh meu-login         # a conta local não vai na cópia
```

Com AD, recrie também `segredos/senha_ldap`, `segredos/ldap_ca` e as variáveis do `.env`. Se a restauração falhar depois de começar a gravar, apague os volumes e repita.

**Limites:**

- Perder o kit e a máquina é perder tudo.
- Até 24 h de dados podem se perder.
- Quem controla a máquina pode apagar as cópias: use destino com versões ou bloqueio de exclusão, ou uma segunda cópia desligada.
- O destino não lê nomes nem conteúdo, mas vê tamanhos, horários e quantidade.
- Não aponte duas instalações para a mesma pasta com o mesmo kit: a retenção de uma apagaria cópias da outra.
- O banco é copiado antes do cofre. Senha **trocada** entre os dois momentos volta com o valor novo, mesmo que o restante do banco seja o anterior.

## 6. API

Tudo em `/api`, JSON, cookie de sessão (`__Host-` com HTTPS) e cabeçalho `x-csrf` nas escritas (menos nas quatro rotas que abrem sessão).

| Método e rota | Função |
| --- | --- |
| `POST /sessao`, `/sessao/local` | entrar pelo AD ou pela conta local |
| `GET`, `DELETE /sessao`; `POST /sessao/confirmar`, `/sessao/senha` | quem sou, sair, confirmar senha, trocar a senha local |
| `GET /config` | público: se há AD e cofre, se é sem login e se falta a primeira conta |
| `POST /primeiro-acesso`, `/sessao/aberta` | criar a primeira conta; abrir sessão no modo `none` |
| `/canais`, `/categorias`; `GET /canais/{id}/informacoes` | listar (só o visível), administrar, ler um canal |
| `GET`, `POST /documentos`; `GET /documentos/{id}` | buscar, criar (com `canal_id`), ler |
| `…/{id}/revisoes`, `/diff`, `/restaurar`, `/arquivado`, `/canal` | editar, histórico, comparar, restaurar, arquivar, mover |
| `/segredos`, `/segredos/{id}/valor`, `/revelar` | cofre |
| `GET /feed`, `/usuarios`, `/auditoria` | novidades, pessoas, auditoria (poder `auditoria`) |
| `/auditoria/{pessoas,sistema,integridade,csv}` | filtros, estado, cadeia e CSV da tela Registros |
| `/contas`, `/equipes`, `/papeis`, `…/acessos`, `/segredos/{id}/reveladores` | permissões |

Detalhes e códigos de erro: [especificação](docs/especificacao-fase-1.md).

## 7. Segurança e limites

- **HTTP em `localhost`:** o navegador não separa cookie por porta. Outro servidor web deste computador, aberto em `localhost`, recebe o cookie da sessão. Se isso importa, use `LASTRO_HOST=lastro.localhost` ou `LASTRO_TLS=sim`.
- **Proxy ou túnel na frente:** as recusas de `none` e de HTTP olham o `.env`. Quem publicar um Lastro "de loopback" por proxy, túnel ou outro arquivo do Compose o expõe sem código de instalação e, em `none`, sem senha.
- **AD não testado de verdade.** A ligação com o AD foi conferida só contra um servidor simulado.
- **Quem invade a API lê o cofre.** É um risco aceito do desenho.
- **Chave do cofre:** sem `segredos/chave_unseal` os dados são perdidos; guarde uma cópia fora da máquina. A chave de recuperação não a substitui, mas permite gerar um token root novo (`infra/iniciar-cofre.sh` faz isso quando falta uma credencial).
- **Filtro de senhas:** não protege senha com menos de 8 caracteres, com menos de 4 entre a primeira e a última letra ou número, ou com mais de 8 pedaços; o cadastro avisa (`protegida: false`) e não procura no histórico. Não decodifica entidades HTML nem escapes de Markdown.
- **Palpites:** o limite de recusas reduz, mas não elimina, a chance de alguém com login deduzir uma senha testando textos. Acompanhe `texto.barrado` na auditoria.
- **Segredos antigos.** Revisões que já tinham `||valor||` escrito antes desta versão continuam em claro.
- **`LDAP_GRUPO_ADMIN`** cria a equipe Administradores com o vínculo pendente: a conta de emergência confirma o grupo antes de ele valer.
- **Sessões** ficam em memória: duram 8 horas e caem se a API reiniciar. Os contadores de tentativas também.
- **Auditoria do banco:** quem for dono das tabelas ou superusuário pode desligar os triggers. A verificação não detecta a remoção das últimas linhas nem uma cadeia inteira refeita.
- **Auditoria do cofre:** fica no volume `bao_auditoria`, com os valores em HMAC. **Se não puder ser gravada, o cofre para de responder.** O próprio contêiner a gira ao passar de 10 MB e guarda os 10 arquivos anteriores (`AUDITORIA_MAXIMO`, em bytes, e `AUDITORIA_GUARDAR` no `.env`); **o mais antigo é apagado**, então copie para fora o que precisar reter por mais tempo. Com menos de 512 MB livres, o aviso aparece em `docker compose logs openbao` e no fim de `infra/copia.sh agora`.
- A API e o OpenBao conversam em HTTP dentro da rede `internal`.
- Apagar `segredos/` mantendo os volumes deixa banco e cofre inacessíveis.

## 8. Testes

```bash
testes/banco.sh    # regras do banco, em Postgres descartável
testes/cofre.sh    # auditoria e reabertura do cofre
testes/copia.sh    # cópia, desastre e restauração (pede rclone e a imagem construída)
testes/api.sh      # API e cliente do cofre, com Postgres e OpenBao descartáveis
testes/identidade.sh # do zero por infra/instalar.sh, sem login, recusas de subida (pede npm ci em web/)
cd web && npm ci && npm run build && npm test && cd ..   # npm test pede Node 24
docker compose build && testes/telas.sh   # telas no navegador, em instalação descartável
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
SENHA=... LOGIN=... testes/roteiro.sh   # contra o Compose de pé (COFRE=1 com o cofre); grava dados de teste
```

Sem contêineres, `cargo test` pula os testes de integração. O AD dos testes é simulado.

## 9. Critérios de aceite

- [x] Sobe do zero com os scripts, sem segredo em arquivo versionável, `docker inspect` ou logs.
- [x] Postgres e OpenBao sem porta no host e sem saída para a internet.
- [x] O cofre reabre sozinho após reinício.
- [x] Endpoints da primeira fase, testados contra Postgres e OpenBao.
- [ ] Entrada por AD: falta testar contra um AD real.
- [x] Telas, com roteiro no navegador, roteiro só com teclado e verificação de acessibilidade.
- [ ] Conta fora do grupo no navegador: coberta só pelos testes da API, porque não há AD de teste.
- [x] Cópia de segurança cifrada e restauração em instalação vazia, com destino local.
- [ ] Cópia contra um destino na nuvem e o timer disparando sozinho.

## 10. Como relatar uma falha de segurança

Não abra issue pública. Use o [relato privado do GitHub](https://github.com/josemurilors/lastro/security/advisories/new) (aba **Security → Report a vulnerability**), com o que você fez, o que esperava e o que aconteceu. Não inclua senhas nem dados reais.

## 11. Autor e licença

José Murilo Rodrigues Sabalo ([@josemurilors](https://github.com/josemurilors)). Licença [MIT](LICENSE).
