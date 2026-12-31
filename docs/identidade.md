# Identidade, uso pessoal e portabilidade

> **Especificação.** Vem depois de `permissoes.md` (entregas 1 e 2). Absorve a identidade das IAs prevista em `espacos.md`.

Meta: quem instala em casa entra sem AD, sem certificado e sem ler documentação. Quem instala numa rede com AD não perde nada. O resto do sistema não sabe de onde a pessoa veio.

Nomes: os espaços são **Humanos** e **IA** em todo lugar que a pessoa lê. Nenhum nome de produto ou de modelo de IA entra em tela, endereço, arquivo ou escopo: a IA usada pode mudar.

## Uma identidade só
Toda forma de entrar produz o mesmo `UserContext`:

| Campo | O que é |
|---|---|
| `id` | a conta no Lastro |
| `role` | `admin`, `editor`, `viewer` ou `ai_reader`: resumo **derivado** das permissões, para mostrar e para integrações |
| `groups` | equipes no Lastro |
| `source` | `local`, `ldap`, `token` ou `aberto` |
| `limites` | só em token: o que ele pode, no máximo |

- Interface `AuthProvider`, com `LocalAuthProvider`, `LdapAuthProvider` e `ApiTokenProvider`. Só ela conhece senha, AD ou token.
- Auditoria, documentos, histórico, referências e permissões recebem `UserContext` e a visão de `acesso.rs`. Um teste falha se um desses módulos citar AD, LDAP ou tipo de conta.
- **Grupos do AD:** com o AD ligado, Configurações › AD liga cada grupo a um dos modelos (*Administra*, *Escreve*, *Só lê*) ou a uma equipe, com nome e local do grupo para conferir. São os mesmos modelos das contas locais. Vale a regra do vínculo pendente de `permissoes.md`.
- **`role` não decide acesso.** Quem decide são equipes, papéis e níveis de `permissoes.md`, que continuam moldáveis. Os quatro nomes viram modelos prontos ao criar alguém: *Administra*, *Escreve*, *Só lê*. `ai_reader` é só de IA. Ter duas regras de acesso abriria brecha entre elas.

## Modos (`AUTH_MODE`)
| Valor | Entra quem |
|---|---|
| `local` (padrão) | contas locais |
| `ldap` | pessoas do AD, mais a conta de emergência |
| `both` | contas locais e AD |
| `none` | ninguém digita senha; só neste computador |

Instalação que já tem `LDAP_URL` e não tem `AUTH_MODE` continua como `both`, com aviso no log. Valor desconhecido, ou `ldap` sem os dados do AD, impede a subida e diz o que falta.

### `none`, sem login
- Só sobe se `ENDERECO_BIND` for `127.0.0.1` ou `::1` **e** `LASTRO_HOST` for `localhost` ou terminar em `.localhost`. Fora disso o Lastro não inicia. **VPN não é loopback:** quem está na VPN é outro computador, então ali use `local`.
- Não é um desvio da segurança: a página abre uma sessão normal da conta local, com o mesmo cookie, origem conferida e proteção contra pedido de outro site.
- **Senha guardada continua trancada.** Qualquer programa deste computador, inclusive uma IA, alcança a página sem login. Mostrar senha e mudar permissão pedem a senha da conta; quem não tem uma cria na hora em que precisar.
- Faixa fixa e discreta: "Aberto neste computador, sem login".
- IA usa token também neste modo. A documentação avisa que, sem login, um programa local pode agir como a pessoa.

## Primeiro acesso
- Sem nenhuma conta, o endereço abre **Criar sua conta**: nome, usuário e senha. É a primeira conta com o papel Administrador, e já entra.
- Em loopback, direto. Em qualquer outro endereço pede também um **código de instalação**, de uso único, mostrado só em `docker compose logs api`: sem ele, o primeiro da rede a abrir a página viraria dono.
- Dois pedidos ao mesmo tempo criam uma conta só. Depois disso a rota deixa de existir (404), inclusive se todas as contas forem desativadas.
- `infra/conta-local.sh` continua para quem prefere o terminal e para recuperar o acesso.

## Sem certificado neste computador
- Instalação nova em loopback atende em `http://localhost`, **sem configurar nada**: sem certificado, sem aviso do navegador. Um comando prepara e sobe tudo: `infra/instalar.sh`.
- Endereço que não é loopback exige HTTPS e não sobe sem ele. `LASTRO_TLS=sim` liga o HTTPS também em localhost; `nao` fora de loopback impede a subida.
- Sem HTTPS, o cookie perde só o prefixo que o exige; continua `HttpOnly` e `SameSite=Strict`.
- Instalação que já existe continua em HTTPS, no mesmo endereço.

## Tokens
- Enviados só em `Authorization: Bearer`, nunca em endereço. Começam com `lastro_`, aparecem uma vez e só o hash é guardado. Validade padrão de 90 dias, máxima de 1 ano. Mostram último uso.
- Refazer ou trocar a senha e desativar a conta revogam os tokens da pessoa. Sair do grupo de acesso do AD também revoga.
- A primeira subida registra a impressão do arquivo de emergência. Uma troca posterior por `infra/conta-local.sh` revoga os tokens dessa conta na subida da API.
- **De uma pessoa** (script, Obsidian): escopos `humanos:ler`, `humanos:escrever`, `ia:ler`, `ia:escrever`. Vale o **menor** entre o escopo e o que a pessoa pode naquele momento. Pessoa desativada, token parado.
- Criar IA ou trocar o token dela exige os poderes `agentes` e `espaco_ia`, e ver todos os canais marcados para as IAs.
- **De uma IA**: identidade própria, criada por quem tem o poder `agentes`, com as regras de `espacos.md`. Nunca escreve no espaço Humanos, mesmo que peçam.
- Ao criar, a primeira pergunta é "Quem vai usar?": *um programa meu* ou *uma IA*.
- Nenhum token mostra ou troca senha, muda permissão, cria token, lê a auditoria ou exporta o que o dono não vê. Limite de pedidos por token; cada gravação por token vai para a auditoria na mesma transação, com o ID do token.

## O que as IAs podem
Duas chaves simples em **Configurações › IA**, com efeito imediato, inclusive sobre token já emitido:
- **Permitir que a IA leia o espaço Humanos**: desligada. Ligar já basta: libera os canais abertos. Canal restrito nunca entra junto; só marcado um a um em "Escolher canais", que é opcional e fica recolhido. A tela diz quantas páginas ficaram visíveis. Texto com senha protegida é omitido. Anexos binários seguem como estão.
- **Permitir que a IA escreva no espaço IA**: ligada. Desligar pausa a escrita de todas.

Ao restringir quem vê um canal, a liberação dele para as IAs cai. Vale também para restrição herdada do grupo. Ampliar o acesso preserva as liberações atuais. Reabrir o canal não restaura a marcação. Canais abertos seguem a chave de leitura. Canais restritos podem ser marcados de novo. Ao liberar um canal, quem usa uma IA com token pode ler o canal por ela.

Desligada, o espaço Humanos não existe para a IA: nem título, nem contagem, nem "Citada em".

## Tela
- **Configurações** com Conta, Pessoas, IA, Tokens, Sessões e Exportar. Sem AD ligado, nada na tela, na ajuda ou nas mensagens fala de AD, LDAP, domínio ou grupo de rede. Com o AD ligado, aparece **Configurações › AD**: servidor, base e conta de leitura (só para conferir; mudam no `.env`), botão Testar conexão e a ligação dos grupos. A senha da conta de leitura nunca aparece.
- Com uma conta só, a tela não fala de equipes nem de papéis até a pessoa adicionar alguém.
- **Sessões:** aparelho, quando entrou, último uso; encerrar uma ou todas as outras.

## Levar tudo embora
- `infra/pacote.sh exportar-tudo <pasta>` e o botão **Exportar tudo** (arquivo `.zip`) geram a árvore `humanos/grupo/canal/pagina.md` e `ia/…`. A tela usa a rota `GET /api/exportar`, que também aceita token de pessoa com leitura nos dois espaços.
- Cabeçalho YAML: `titulo`, `tipo`, `descricao`, `espaco` (`humanos` ou `ia`), `estado`, `autor`, `criado_em`, `alterado_por`, `alterado_em`, `revisao`. Texto sempre entre aspas quando houver risco de o YAML ler errado. Abre no Obsidian; `[[links]]` continuam funcionando.
- Pela tela sai só o que a pessoa vê. Pela linha de comando, tudo, com a lista do que é restrito.
- Senha nunca sai. Ao importar, autoria e data do arquivo são só informação: quem importou é o autor. O que veio de `ia/` volta para a IA como não revisado.
- **Cópia em Markdown agendada:** `exportar-tudo <pasta> --guardar 7`, com `agendar` como em `copia.sh`. Escreve numa pasta nova, confere e só então troca o nome; falha não apaga a anterior. O destino é uma pasta, inclusive montada de outro computador, ou qualquer armazenamento que o `rclone` conheça (S3 e compatíveis, entre outros), como em `copia.sh`. Avisa que é texto aberto e **não substitui** a cópia cifrada, que leva histórico, senhas e permissões.

## Acessibilidade
Vale `leitura.md`: árvore com `role="tree"`, `treeitem` e `aria-expanded`, abas por setas, foco visível, contraste medido nos dois temas, movimento e tema do sistema.

## Entregas
Cada uma termina com a lista exata de arquivos criados e alterados, as variáveis novas (também no `.env.example` e no README) e como testar `local`, `none` e a exportação.
1. `AuthProvider`, `AUTH_MODE`, primeiro acesso, `none` e `http://localhost`.
2. Tokens, identidade das IAs, as duas chaves, sessões.
3. Exportar tudo, `.zip` e agendamento (feito).

## Aceite
1. Do zero, sem editar `.env`, sem AD e sem certificado: `infra/instalar.sh` até a primeira página escrita em menos de 5 minutos, sem aviso do navegador e sem terminal depois da subida.
2. `none` não sobe com `0.0.0.0`, IP de rede, IP de VPN nem nome público; página de outro site não consegue ler nem gravar; mostrar senha pede senha.
3. Primeiro acesso fora de loopback sem código é recusado; dois ao mesmo tempo criam uma conta; depois de criada, 404.
4. Mesma pessoa e mesmas permissões, entrando por local, AD e token com todos os escopos: as mesmas respostas em todas as rotas de leitura.
5. Token acima do que a pessoa pode não ganha nada; perder a permissão vale no pedido seguinte; revogado e vencido dão 401.
6. IA com a chave desligada: nada do espaço Humanos em nenhuma rota, busca, referência, erro ou tempo de resposta que denuncie; tentativa de escrever no espaço Humanos recusada com qualquer chave.
7. Com AD, uma pessoa de cada grupo ligado recebe o mesmo que uma conta local do mesmo modelo. Sem AD, uma varredura da tela e das respostas não acha os termos escondidos.
8. Exportar tudo, importar em instalação vazia e exportar de novo dá os mesmos textos; YAML lido por um leitor de verdade; nenhuma senha cadastrada nos arquivos.
9. Instalação atual atualiza sem mudar quem entra nem o que cada um vê.
