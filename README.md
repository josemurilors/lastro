<div align="center">

<img src="web/public/icone.svg" width="96" alt="Ícone do Lastro: três blocos empilhados, o maior na base">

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
| **Estado** | API, telas, permissões, registros, tokens, imagens, memória para IAs, importar livros (sem OCR) e cópia cifrada prontos; acesso a servidores e eliminação de dados só especificados |
| **Contexto** | Documentação com histórico e cofre de senhas, em instalação própria |
| **Alvo** | Computador pessoal ou servidor em rede local ou VPN |

## Sumário

[Início rápido](#início-rápido) · [Objetivo](#1-objetivo) · [Entrada e perfis](#2-entrada-e-perfis) · [Arquitetura](#3-arquitetura) · [Estrutura](#4-estrutura-do-repositório) · [Regras](#5-regras-garantidas) · [Cópia](#6-cópia-de-segurança) · [API e IAs](#7-api-tokens-e-ias) · [Segurança](#8-segurança-e-limites) · [Testes](#9-testes) · [Falhas de segurança](#10-como-relatar-uma-falha-de-segurança) · [Critérios](#11-critérios-de-aceite) · [Autor e licença](#12-autor-e-licença)

## Início rápido

Requisitos: Docker com Compose, `openssl` e as portas 80 e 443 livres.

```bash
infra/instalar.sh   # prepara os segredos, constrói e sobe tudo
```

Numa instalação nova, o script termina com `Lastro no ar: http://localhost`. Abra o endereço e preencha **Criar sua conta**: é a primeira conta, já Administrador. Não há certificado nem `.env` para editar.

Numa instalação que já existe (há `.env` ou `segredos/`), o script não muda o `.env` nem o endereço, mas **reconstrói a imagem e recria os contêineres**: faça uma cópia antes. O padrão continua `https://lastro.localhost`, com o certificado da autoridade local do Caddy (o navegador avisa na primeira vez, e o `curl` pede `-k`).

`infra/conta-local.sh <login>` cria a conta local de emergência pelo terminal e serve para recuperar o acesso. Os comandos `infra/pacote.sh` que gravam conteúdo precisam dela.

## 1. Objetivo

Guardar documentação de um jeito que dê para saber quem mudou o quê, comparar e voltar atrás, sem que senhas acabem escritas no meio do texto.

- Páginas organizadas em espaço, grupo e canal.
- Editor em blocos (Texto, Campos, Senha, Código, Imagem) guardado como Markdown.
- [Memória para IAs](docs/memoria.md): buscar, abrir e guardar pela API ou pelo MCP local, com as fontes citadas.
- Documentos com autoria, diff por linha e palavra, restauração e links `[[assim]]`.
- Cofre de senhas no OpenBao; o banco guarda só rótulo e impressões.
- Auditoria encadeada por hash, com a tela **Registros** para quem tem o poder `auditoria` ([detalhes](docs/registros.md)).
- Grupo ou canal restrito não aparece para quem está fora dele (lista, busca, novidades e endereço direto respondem como se não existisse). O acesso é dado a pessoas e equipes (Ver, Escrever, Gerenciar); canal restrito dentro de grupo restrito exige os dois. Só a conta de emergência vê tudo ([permissões](docs/permissoes.md)).
- Cópia de segurança diária cifrada, com restauração.
- [Exportar tudo](docs/pacote.md#exportar-tudo) em Markdown, em ZIP pela tela ou por `infra/pacote.sh exportar-tudo`. É texto aberto e não substitui a cópia cifrada.
- [Importar livros](docs/importar-livros.md) pela tela, só para administrador: Markdown, EPUB e PDF com texto viram um canal no espaço IA, um capítulo por página, com prévia antes de gravar. O conversor é isolado e opcional: ligue com `docker compose --profile livros up -d --build`. **Ainda não há OCR**, então PDF escaneado é recusado, e só um manual curto em PDF (5 capítulos e índices) foi medido, **nenhum livro grande**.
- Troca de senha da conta local pelo painel.
- Aviso quando o servidor demora, sem perder o texto.

**Por que este projeto:** histórico conferível, senhas fora do texto e um espaço separado para o que as IAs escrevem, na mesma instalação e na sua máquina. **Não use se** as notas são só suas, sem senha e sem precisar de histórico: uma pasta de Markdown resolve com menos trabalho.

**Não faz hoje:** chamada a modelos de IA fora do servidor (o único é o de [vetores](docs/memoria.md#vetores), local e opcional), sincronização entre instalações.

**O que vem a seguir.** Só o que ainda não está pronto:

| Item | Especificação | Estado |
| --- | --- | --- |
| OCR na importação de livros | [docs/importar-livros.md](docs/importar-livros.md#ocr) | especificado; depende de medir com um livro real |
| Eliminar dados pessoais | [docs/eliminacao.md](docs/eliminacao.md) | especificado, detalhes a aprovar |
| Acesso a servidores por IA | [docs/acesso-a-servidores.md](docs/acesso-a-servidores.md) | especificado |

## 2. Entrada e perfis

| | Pessoal | Servidor |
| --- | --- | --- |
| Endereço | `http://localhost`, só neste computador | o da sua rede, em HTTPS |
| Entrada | conta local, ou sem login (`AUTH_MODE=none`) | AD por LDAPS e conta local de emergência |
| Cofre | ligado na instalação nova | ligado |

- O código, o Compose e o banco são os mesmos; muda o `.env` ([.env.example](.env.example)). Depois de editar, rode `docker compose up -d`.
- **Sem login, qualquer programa deste computador, inclusive uma IA, pode agir como você.**
- O login da conta local não pode existir no AD: a pessoa do AD não conseguiria entrar.
- Sem o cofre, só as rotas de senhas param (503).

Modos de entrada, primeiro acesso, senha esquecida, cofre, AD e limite de imagens: [docs/instalacao.md](docs/instalacao.md).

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

O OpenBao só existe no perfil `cofre`; o conversor de livros, no perfil `livros`, numa rede própria e sem saída.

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
testes/       banco, migração, cofre, API, identidade, telas, pacote, cópia e roteiro curl
docs/         instalação, API, segurança, cópia e especificações, inclusive do que ainda não existe
```

## 5. Regras garantidas

- Edição em cima de versão velha é recusada com 409 e devolve a versão atual.
- O autor vem sempre da sessão; usuário nunca é apagado, só desativado.
- Dois espaços: **Humano** (o que as pessoas escrevem) e **IA** (o que as IAs escrevem). O espaço IA só existe para quem tem o poder `espaco_ia` (administradores), não tem "quem vê" e marca tudo como "não revisado" até alguém mover para o Humano ([detalhes](docs/espacos.md)). Ao atualizar uma instalação antiga, a migração leva os canais `hermes` para o espaço IA e **tira o "quem vê"** dos que eram restritos: passam a ser só dos administradores. As IAs escrevem nele com token próprio.
- Conteúdo entra e sai em pastas de Markdown, sem levar senha nem permissão: `infra/pacote.sh` ([formato](docs/pacote.md)).
- Mudança de permissão mostra antes quem ganha e quem perde acesso. Grupo do AD só vale depois que um administrador confirma qual é.
- `||valor||` no texto vai para o cofre e vira `{{secret:id}}` antes de chegar ao banco; sem cofre, nada é salvo. Vale fora de bloco de código: `a || b || c` numa linha guarda `b`, e a caixa mostra isso antes de enviar.
- A API não altera nem apaga revisões ou auditoria; `verificar_auditoria()` e `verificar_revisoes()` acusam adulteração.
- Senha cadastrada é barrada em texto, título e resumo. Cada recusa é auditada e, após 5 em 15 minutos, a pessoa recebe 429 nas escritas.
- Chave ou token de formato conhecido (OpenAI, GitHub, AWS, chave privada e outros) é barrado mesmo sem estar cadastrado, venha de pessoa, IA ou pacote ([limites](docs/seguranca.md)).
- Ao cadastrar ou trocar uma senha, a resposta lista em `encontrada_em` onde ela já está escrita.
- Revelar exige estar entre quem pode revelar aquela senha, confirmar a própria senha e gravar a auditoria antes.

## 6. Cópia de segurança

Banco e cofre, cifrados pelo `rclone crypt` antes de sair da máquina. Precisa de `rclone` e da instalação de pé.

```bash
infra/copia.sh preparar meu-remoto:lastro   # remoto do seu rclone.conf, ou uma pasta local
infra/copia.sh kit       # mostra o kit; guarde fora da máquina e confirme
infra/copia.sh agora     # copia, baixa de volta e confere
infra/copia.sh agendar   # timer diário do systemd
```

**Perder o kit e a máquina é perder tudo.** Até 24 h de dados podem se perder. Restauração, retenção e limites: [docs/copia.md](docs/copia.md).

## 7. API, tokens e IAs

Tudo em `/api`, em JSON. A tela usa cookie de sessão; scripts e IAs usam um token criado em **Configurações**:

```bash
curl -H "Authorization: Bearer $LASTRO_TOKEN" http://localhost/api/documentos
```

- O token de uma pessoa nunca pode mais que ela. O de uma IA escreve só no espaço IA e só lê o espaço Humanos se essa chave estiver ligada.
- Nenhum token mostra senha nem muda permissão.
- Clientes de IA podem consultar a memória e guardar nela pelo [MCP local](docs/mcp.md).

Rotas, escopos e limites: [docs/api.md](docs/api.md).

## 8. Segurança e limites

- **Quem invade a API lê o cofre.** É um risco aceito do desenho.
- **Guarde `segredos/chave_unseal` fora da máquina:** sem ela, as senhas do cofre são perdidas. Apagar `segredos/` mantendo os volumes deixa banco e cofre inacessíveis.
- **Não publique uma instalação pessoal por proxy ou túnel:** ela fica exposta sem código de instalação e, em `none`, sem senha.
- **O filtro de senhas não pega tudo:** senha curta, com menos de 8 caracteres, por exemplo, não é protegida.
- **Se a auditoria do cofre não puder ser gravada, o cofre para de responder**; o arquivo mais antigo dela é apagado na rotação.

Lista completa: [docs/seguranca.md](docs/seguranca.md).

## 9. Testes

```bash
testes/banco.sh    # regras do banco, em Postgres descartável
testes/cofre.sh    # auditoria e reabertura do cofre
testes/migracao.sh # migração de permissões sobre dados ao acaso
testes/pacote.sh   # levar e trazer Markdown (pede a imagem construída e Python com PyYAML)
testes/copia.sh    # cópia, desastre e restauração (pede rclone e a imagem construída)
testes/api.sh      # API e cliente do cofre, com Postgres e OpenBao descartáveis
python3 testes/hook.py # consulta automática do Claude Code, contra API falsa
testes/identidade.sh # do zero por infra/instalar.sh, sem login, recusas de subida (pede npm ci em web/)
cd web && npm ci && npm run build && npm test && cd ..   # npm test pede Node 24
docker compose build && testes/telas.sh   # telas no navegador, em instalação descartável
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
SENHA=... LOGIN=... testes/roteiro.sh   # contra o Compose de pé (COFRE=1 com o cofre); grava dados de teste
```

Sem contêineres, `cargo test` pula os testes de integração. O AD dos testes é simulado.

## 10. Como relatar uma falha de segurança

Não abra issue pública. Use o [relato privado do GitHub](https://github.com/josemurilors/lastro/security/advisories/new) (aba **Security → Report a vulnerability**), com o que você fez, o que esperava e o que aconteceu. Não inclua senhas nem dados reais.

## 11. Critérios de aceite

- [x] Sobe do zero com os scripts, sem segredo em arquivo versionável, `docker inspect` ou logs.
- [x] Postgres e OpenBao sem porta no host e sem saída para a internet.
- [x] O cofre reabre sozinho após reinício.
- [x] Endpoints da primeira fase, testados contra Postgres e OpenBao.
- [ ] Entrada por AD: falta testar contra um AD real.
- [x] Telas, com roteiro no navegador, roteiro só com teclado e verificação de acessibilidade.
- [ ] Conta fora do grupo no navegador: coberta só pelos testes da API, porque não há AD de teste.
- [x] Cópia de segurança cifrada e restauração em instalação vazia, com destino local.
- [ ] Cópia contra um destino na nuvem e o timer disparando sozinho.

## 12. Autor e licença

José Murilo Rodrigues Sabalo ([@josemurilors](https://github.com/josemurilors)). Licença [MIT](LICENSE).
