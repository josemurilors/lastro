<div align="center">

# Lastro

*Documentação e memória para pessoas e IAs, no seu computador ou no seu servidor.*

</div>

<p align="center">
  <img src="https://img.shields.io/badge/status-em_desenvolvimento-yellow" alt="Status: em desenvolvimento">
  <img src="https://img.shields.io/badge/licen%C3%A7a-MIT-blue" alt="Licença MIT">
  <img src="https://img.shields.io/badge/stack-Rust_%7C_PostgreSQL_%7C_OpenBao-blueviolet" alt="Stack: Rust, PostgreSQL e OpenBao">
</p>

> **Em desenvolvimento. Não use com dados reais.** Ainda não há backup, e a entrada por AD nunca foi testada contra um AD de verdade. Uma migração não tem volta: faça `pg_dump` antes de atualizar.

| | |
| --- | --- |
| **Versão** | 0.1.0 |
| **Estado** | API e telas da primeira fase prontas; backup e memória para IAs ainda não |
| **Contexto** | Documentação com histórico e cofre de senhas, em instalação própria |
| **Alvo** | Computador pessoal ou servidor em rede local ou VPN |

## Sumário

[Início rápido](#início-rápido) · [Objetivo](#1-objetivo) · [Perfis](#2-perfis-de-instalação) · [Arquitetura](#3-arquitetura) · [Estrutura](#4-estrutura-do-repositório) · [Regras](#5-regras-garantidas) · [API](#6-api) · [Segurança](#7-segurança-e-limites) · [Testes](#8-testes) · [Critérios](#9-critérios-de-aceite) · [Falhas de segurança](#10-como-relatar-uma-falha-de-segurança) · [Licença](#11-autor-e-licença)

## Início rápido

Requisitos: Docker com Compose, `openssl` e as portas 80 e 443 livres.

```bash
infra/preparar.sh               # segredos locais em ./segredos (não sobrescreve)
docker compose build
infra/conta-local.sh meu-login  # pede a senha sem eco
docker compose up -d
curl -k https://lastro.localhost/healthz
```

Abra `https://lastro.localhost` e entre com a conta criada. O certificado vem da autoridade local do Caddy: o navegador avisa na primeira vez, e o `curl` pede `-k`.

## 1. Objetivo

Guardar documentação de um jeito que dê para saber quem mudou o quê, comparar e voltar atrás, sem que senhas acabem escritas no meio do texto.

- Grupos e canais, como num chat: cada informação é um documento, a mais nova embaixo.
- Editor em blocos (Texto, Campos, Senha, Código) guardado como Markdown.
- Documentos com autoria, diff por linha e palavra, restauração e links `[[assim]]`.
- Cofre de senhas no OpenBao; o banco guarda só rótulo e impressões.
- Auditoria encadeada por hash.

**Não faz:** terminal remoto, chamada a modelos de IA, sincronização entre instalações.

**Planejado:** memória para IAs sobre os mesmos documentos. É só uma [especificação](docs/memoria.md), ainda sem código.

## 2. Perfis de instalação

O código, o Compose e o banco são os mesmos; muda o `.env` (veja [.env.example](.env.example)).

| | Pessoal | Servidor |
| --- | --- | --- |
| Endereço | `https://lastro.localhost`, só loopback | `ENDERECO_BIND` e `LASTRO_HOST` da sua rede |
| Entrada | conta local | AD por LDAPS (`LDAP_*`) e conta local de emergência |
| Cofre | opcional | ligado |

**O login da conta local não pode existir no AD.** Com o mesmo login, a pessoa do AD não consegue entrar.

**Cofre:** ponha `COMPOSE_PROFILES=cofre` no `.env`, rode `docker compose up -d` e, uma vez, `infra/iniciar-cofre.sh`. Sem ele, as rotas de segredos respondem 503 e o resto funciona. Com o perfil fora do `.env`, o `docker compose down` não alcança o contêiner do cofre: use `--profile cofre`.

**AD:** além das variáveis, ponha a senha da conta de leitura em `segredos/senha_ldap` e a CA do domínio (PEM) em `segredos/ldap_ca`. A API confere as contas a cada 5 minutos; AD fora do ar não desativa ninguém.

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
infra/        preparação, conta local, cofre, papéis do Postgres
testes/       banco, cofre, API, telas e roteiro curl
docs/         especificações
```

## 5. Regras garantidas

- Edição em cima de versão velha é recusada com 409 e devolve a versão atual.
- O autor vem sempre da sessão; usuário nunca é apagado, só desativado.
- Grupo ou canal restrito a um grupo do AD não aparece para quem está fora dele (lista, busca, novidades e endereço direto respondem como se não existisse). Canal restrito dentro de grupo restrito exige os dois. A conta local vê tudo.
- `||valor||` no texto vai para o cofre e vira `{{secret:id}}` antes de chegar ao banco; sem cofre, nada é salvo. Vale fora de bloco de código: `a || b || c` numa linha guarda `b`, e a caixa mostra isso antes de enviar.
- A API não altera nem apaga revisões ou auditoria; `verificar_auditoria()` e `verificar_revisoes()` acusam adulteração.
- Senha cadastrada é barrada em texto, título e resumo. Cada recusa é auditada e, após 5 em 15 minutos, a pessoa recebe 429 nas escritas.
- Ao cadastrar ou trocar uma senha, a resposta lista em `encontrada_em` onde ela já está escrita.
- Revelar exige pertencer ao grupo, confirmar a própria senha e gravar a auditoria antes.

## 6. API

Tudo em `/api`, JSON, cookie `__Host-` e cabeçalho `x-csrf` nas escritas (menos nas duas entradas).

| Método e rota | Função |
| --- | --- |
| `POST /sessao`, `/sessao/local` | entrar pelo AD ou pela conta local |
| `GET`, `DELETE /sessao`; `POST /sessao/confirmar` | quem sou, sair, confirmar senha |
| `GET /config` | público: se há AD e cofre |
| `/canais`, `/categorias`; `GET /canais/{id}/informacoes` | listar (só o visível), administrar, ler um canal |
| `GET`, `POST /documentos`; `GET /documentos/{id}` | buscar, criar (com `canal_id`), ler |
| `…/{id}/revisoes`, `/diff`, `/restaurar`, `/arquivado`, `/canal` | editar, histórico, comparar, restaurar, arquivar, mover |
| `/segredos`, `/segredos/{id}/valor`, `/revelar` | cofre |
| `GET /feed`, `/usuarios`, `/auditoria` | novidades, pessoas, auditoria (administradores) |

Detalhes e códigos de erro: [especificação](docs/especificacao-fase-1.md).

## 7. Segurança e limites

- **Quem invade a API lê o cofre.** É um risco aceito do desenho.
- **Chave do cofre:** sem `segredos/chave_unseal` os dados são perdidos; guarde uma cópia fora da máquina. A chave de recuperação não a substitui, mas permite gerar um token root novo (`bao operator generate-root`).
- **Filtro de senhas:** não protege senha com menos de 8 caracteres, com menos de 4 entre a primeira e a última letra ou número, ou com mais de 8 pedaços; o cadastro avisa (`protegida: false`) e não procura no histórico. Não decodifica entidades HTML nem escapes de Markdown.
- **Palpites:** o limite de recusas reduz, mas não elimina, a chance de alguém com login deduzir uma senha testando textos. Acompanhe `texto.barrado` na auditoria.
- **Restrição é de leitura.** Quem vê um canal pode escrever e editar nele. Revisões antigas que já tinham `||valor||` escrito antes desta versão continuam em claro.
- **Quem restringe um canal a um grupo em que não está** deixa de vê-lo; só a conta local desfaz.
- **Sessões** ficam em memória: duram 8 horas e caem se a API reiniciar. Os contadores de tentativas também.
- **Auditoria do banco:** quem for dono das tabelas ou superusuário pode desligar os triggers. A verificação não detecta a remoção das últimas linhas nem uma cadeia inteira refeita.
- **Auditoria do cofre:** fica no volume `bao_auditoria`, com os valores em HMAC. **Se não puder ser gravada, o cofre para de responder.** A rotação é manual:

```bash
docker compose exec openbao mv /openbao/logs/auditoria.log /openbao/logs/auditoria.log.1
docker compose kill -s HUP openbao   # reabre o arquivo; sobrescrever o .1 perde o anterior
```

- A API e o OpenBao conversam em HTTP dentro da rede `internal`.
- Apagar `segredos/` mantendo os volumes deixa banco e cofre inacessíveis.

## 8. Testes

```bash
testes/banco.sh    # regras do banco, em Postgres descartável
testes/cofre.sh    # auditoria e reabertura do cofre
testes/api.sh      # API e cliente do cofre, com Postgres e OpenBao descartáveis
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
- [ ] Backup.

## 10. Como relatar uma falha de segurança

Não abra issue pública. Use o [relato privado do GitHub](https://github.com/josemurilors/lastro/security/advisories/new) (aba **Security → Report a vulnerability**), com o que você fez, o que esperava e o que aconteceu. Não inclua senhas nem dados reais.

## 11. Autor e licença

José Murilo Rodrigues Sabalo ([@josemurilors](https://github.com/josemurilors)). Licença [MIT](LICENSE).
