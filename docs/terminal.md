# Terminal e ponte de agentes

> **Especificação.** Vem depois das permissões e da entrega 1 de `identidade.md` (`AUTH_MODE`). O painel onde o terminal aparece está em `leitura.md`.

Abrir um terminal ao lado da página, para usar Claude Code, Codex, OpenCode ou o shell, neste computador ou num servidor dedicado. Quem usa sozinho liga e usa. Quem usa em equipe não ganha uma porta aberta no servidor do Lastro.

## Peças
A API guarda o banco e fala com o cofre; ela **nunca** abre shell nem SSH. Quem abre é a **ponte**, um programa pequeno e separado (`crates/ponte`), sem acesso ao banco, ao cofre ou aos segredos da API. As duas conversam por um soquete Unix.

| Ponte | Onde roda | Abre |
|---|---|---|
| `ponte` (contêiner, perfil `terminal`) | no Compose, em rede própria, fora de `internal` | SSH |
| ponte local (`infra/ponte-local.sh instalar`) | no próprio computador, como a pessoa, por `systemd --user` | terminal local e IA local |

A ponte local existe porque o Lastro roda em contêiner: um terminal aberto lá dentro não veria os arquivos nem o `claude` da pessoa. Ela nunca roda como root, e o soquete só é acessível a ela e à API. Só Linux nesta entrega.

```text
navegador (xterm.js) ─ WebSocket ─ API: quem é, pode, registra ─ soquete ─ ponte ─ PTY ou ssh
```

### Contrato
`trait TerminalBackend`: `abrir(alvo, tamanho) -> sessão`, `testar(alvo)`. A sessão tem entrada, saída, `redimensionar`, `encerrar` e fim com código. Implementações: `local_pty` e `ssh`. `maestro` é só um valor reservado do tipo: a API o recusa com "ainda não disponível" e a tela não o oferece. Um teste com backend falso prova que um terceiro tipo entra sem mudar o WebSocket nem o componente da tela.

`ssh` usa o cliente OpenSSH dentro de um PTY, com a mesma sessão do `local_pty`. Não se escreve um cliente SSH.

## Destinos (`terminal_alvos`)
| Campo | Regra |
|---|---|
| `id`, `nome` | nome curto, é o que todos veem |
| `tipo` | `local_pty`, `ssh`, `maestro` (reservado) |
| `host`, `porta`, `usuario` | só em `ssh` |
| `impressao_host` | identidade do servidor, aceita por quem cadastrou |
| `comando_inicial` | opcional: `claude`, `codex`, `opencode` ou outro |
| `ativo` | desligar encerra as sessões |
| quem usa | pessoas e equipes, como nas permissões |

- Host, porta e usuário só saem da API para quem administra destinos. Os outros recebem nome, tipo e estado, inclusive nas mensagens de erro.
- Valores vão ao `ssh` como argumentos separados, nunca por shell. Host ou usuário que comece com `-` ou tenha espaço ou caractere de controle é recusado.
- Só Administrador cria, muda ou remove. Remover arquiva: os registros continuam citando o destino.

## SSH
- **Só chave.** Senha, teclado interativo, encaminhamento de agente, de porta e de X11 ficam desligados. Não há campo de senha.
- A ponte **gera** a chave (Ed25519, uma por destino) no volume dela. A tela mostra só a chave pública e a linha para colar no `authorized_keys`, já com `restrict,pty`. Chave privada não tem rota de saída, não entra na API, no navegador, em log nem na cópia de segurança; ao restaurar, gera-se outra.
- **Identidade do servidor:** o primeiro teste mostra a impressão e pede que a pessoa confira. Mudou depois, não conecta e avisa. Nunca aceita sozinho.
- A documentação recomenda um usuário próprio para os agentes no destino, sem sudo.

## Terminal local
- `ALLOW_LOCAL_PTY=true` e `AUTH_MODE` `none` ou `local`. Com `ldap` ou `both` fica sempre bloqueado, e o Lastro não sobe se as duas coisas forem pedidas juntas.
- Com `none`, vale também a regra de só atender em loopback.
- A ponte local tem a própria trava: sem ser instalada, a variável sozinha não abre nada.
- Ambiente limpo: nada da API passa para o shell. O shell é o da pessoa, na pasta dela.
- A tela diz uma vez, em palavras simples: "Quem entra no Lastro com essa permissão usa este computador como você."

## Quem pode
- Poder novo `terminal` nos papéis (`terminal:connect` em token), além de estar em "quem usa" do destino. Administrador pode tudo.
- **A senha da conta é pedida ao abrir o primeiro terminal de cada sessão**, inclusive com `AUTH_MODE=none`, com o mesmo mecanismo de mostrar senha. Sem isso, qualquer programa que alcance a página ganharia um shell.
- Token só de pessoa e só com `terminal:connect`, que nunca vem marcado e vale no máximo 30 dias. **Token de IA nunca abre terminal.**
- Sair, perder a permissão, ser desativado ou ter o destino desligado encerra a sessão em até 15 s.
- Limites: 4 sessões por pessoa e 20 por instalação, ajustáveis.

## WebSocket
`GET /api/v1/terminal/ws?target=<id>`.
- Confere, antes de aceitar: `UserContext`, permissão, `Origin` igual ao endereço do Lastro, `Host` conhecido e senha confirmada. Token só no cabeçalho, nunca no endereço.
- Binário para entrada e saída; JSON para `resize`, `estado` e `fim`. `cols` de 2 a 500, `rows` de 1 a 200, mensagem de até 64 KB. PTY junta `stdout` e `stderr`, como todo terminal.
- Saída rápida demais faz a ponte esperar, sem encher a memória. Sinal de vida a cada 20 s.
- **Cair não mata o agente.** A sessão espera 10 minutos (ajustável), com os últimos 256 KB só em memória, e reconectar volta nela. Só a mesma pessoa na mesma sessão de login. Fechar no botão encerra de verdade, com os processos filhos.
- Reiniciar a ponte encerra as sessões, e a tela diz isso. Quem precisa de trabalho longo usa `tmux` no destino.

## Tela
**Painel**, aba **Terminal**, que só aparece para quem pode usar algum destino:
- No topo, menu de destinos com nome e tipo; estado em texto e símbolo: conectado, reconectando, desconectado; botões Reconectar e Encerrar.
- Trocar de destino não encerra o anterior. O menu mostra quais estão abertos.
- `xterm.js` com ajuste ao tamanho do painel. Copiar com `Ctrl+Shift+C`, colar com `Ctrl+Shift+V`; colar várias linhas pede confirmação. Atalhos do Lastro não disparam lá dentro, e `Ctrl+Shift+Esc` devolve o foco à página. Modo de leitor de tela disponível.
- Saída do terminal é texto não confiável: link só abre com clique, em aba nova e só `http` e `https`; sequência que grava na área de transferência ou muda o título é ignorada.
- `xterm.js` carrega só ao abrir a aba. A política de conteúdo das outras páginas não afrouxa: se ele exigir estilo embutido, o terminal fica num quadro próprio, com a política dele.

**Configurações › Terminal e agentes:**
- Lista de destinos com estado, e Adicionar. Primeiro: "Este computador" ou "Outro servidor". Local pede só nome e comando inicial.
- **Testar conexão** diz o que houve e o que fazer: servidor não respondeu; recusou a chave; identidade mudou; comando não encontrado; terminal local desligado pela configuração; ponte parada.
- Teste limitado a 10 por minuto e só para destino salvo, para não servir de varredor de rede.

## IA local por HTTP (opcional)
- Um endereço compatível com Ollama ou com a API da OpenAI, por exemplo `http://localhost:11434`, e o modelo. Botão Testar, que lista os modelos.
- `localhost` significa o computador da pessoa: o pedido sai pela ponte local. Outro endereço sai pela ponte do Compose. A API não faz o pedido.
- Só Administrador muda. Só `http` e `https`, sem seguir redirecionamento, sem faixa de metadados de nuvem, com limite de tempo e tamanho.
- Se houver chave, ela é gravada e nunca mostrada de volta.
- Primeiro uso: **Resumir esta página**, que manda o texto já sem senhas e mostra o resultado sem gravar. Conteúdo do espaço Humanos exige a chave "Permitir que a IA leia o espaço Humanos".

## Registros
- `terminal.aberto` e `terminal.encerrado`: quem, destino, tipo, início, fim, duração, motivo. Também recusa, teste e mudança de destino. Se o registro de abertura falhar, o terminal não abre.
- **O que se digita e o que aparece não é gravado**, nem em log: pode conter senha. A tela de Registros diz isso.

## O que o Lastro não garante
- Dentro do terminal, quem pede aprovação antes de um comando é o próprio agente (Claude Code, Codex). O Lastro não vê nem barra comandos. Por isso a tela avisa se o comando inicial desligar essa confirmação (`--dangerously-skip-permissions` e equivalentes), e pede que a pessoa confirme.
- Um agente no terminal pode ler o que o usuário daquele computador lê. As chaves "o que as IAs podem" valem para o Lastro, não para o disco.
- Com terminal local ligado, invadir a conta do Lastro é ter o computador. Por isso vem desligado.

## Configuração
| Variável | Padrão | Para quê |
|---|---|---|
| `ALLOW_LOCAL_PTY` | `false` | permite terminal neste computador |
| `TERMINAL_ESPERA_MIN` | `10` | quanto a sessão espera depois de cair |
| `TERMINAL_MAX_PESSOA` | `4` | sessões por pessoa |
| `TERMINAL_MAX_TOTAL` | `20` | sessões na instalação |
| `COMPOSE_PROFILES=terminal` | desligado | liga a ponte de SSH |

## Entregas
1. Ponte, contrato, `local_pty`, WebSocket, permissão, registros e a aba com um destino local.
2. SSH, menu de destinos, Configurações e teste de conexão.
3. IA local por HTTP.

Cada uma lista arquivos criados e alterados, variáveis, esquema dos destinos e como testar a troca entre local e remoto.

## Aceite
1. Local: instalar, ligar a variável, abrir, rodar um comando, redimensionar, `Ctrl+C`, acentos e um programa de tela cheia (`vim`, `claude`) funcionam. Nenhum passo de SSH.
2. SSH contra um contêiner `sshd` de teste: mesma lista, com troca local ↔ remoto pelo menu sem perder nenhuma das duas.
3. Rede cai por 60 s com processo rodando: reconecta na mesma sessão.
4. Recusado: outra origem, sem senha confirmada, sem o poder, fora de "quem usa", token de IA, destino desligado, `local_pty` com AD.
5. Perder a permissão com o terminal aberto encerra em 15 s, sem processo órfão.
6. Varredura das respostas, do HTML, dos logs, da auditoria e da cópia não acha chave privada; host e usuário não aparecem para quem não administra.
7. Servidor com identidade trocada não conecta. Host `-oProxyCommand=…` é recusado.
8. A ponte não alcança Postgres nem OpenBao; a API não tem `ssh` nem shell de terminal.
9. `cat` de 200 MB não passa de 64 MB de memória na API e na ponte, e `Ctrl+C` responde em até 1 s.
10. Marcador digitado no terminal não aparece em nenhum log nem na auditoria.
