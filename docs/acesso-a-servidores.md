# Acesso a servidores por IA, sem revelar a senha

> **Desenho aprovado em 2026-12-31, com SSH e WinRM. Só a etapa 1 da [ordem](#ordem) está implementada: banco, cofre e executor com SSH. Ainda não há rota, tela nem ferramenta MCP, então ninguém usa isto pelo Lastro.**

Meta: a pessoa pede "veja o disco do servidor-web", a IA pede o comando ao Lastro, o Lastro entra no servidor e devolve só a saída. A credencial nunca chega à IA, à API na hora do uso, nem ao servidor acessado.

## Decidido pelo usuário
- SSH com usuário local de cada servidor; WinRM com a conta do Claude no AD.
- O Lastro fica num servidor separado, só para isso.
- Usar sem revelar, por um executor separado (30/12).
- O terminal interativo continua fora do escopo (31/12). Aqui há um comando por vez, sem sessão aberta.

## Fora da primeira versão
Terminal, `sudo` e elevação, cópia de arquivos, salto de um servidor para outro, SSH com senha, NTLM, Basic, CredSSP, roteadores e painéis web. **Controlador de domínio não é cadastrado como destino.**

## Caminhos considerados
| Caminho | A favor | Contra |
| --- | --- | --- |
| **Executor separado: chave no SSH, Kerberos no WinRM (proposto)** | nem a chave nem a senha do AD vão ao servidor acessado | instalar a mesma chave pública em cada Linux; exige HTTPS no WinRM |
| Executor com a senha do usuário local no SSH | nada a instalar no Linux | a senha vai ao servidor a cada conexão; servidor invadido a captura |
| Certificado SSH de curta duração | dispensa senha fixa | não atende WinRM; configura servidor por servidor |
| Preencher a senha no computador da IA | menos peças | a IA pode capturá-la |

## Como funciona
```text
IA ──pede comando──> API ──grava pedido──> Postgres <──busca aprovado── executor
                      ^                                                  │
pessoa ──aprova───────┘                       cofre ──chave ou senha─────┤
                                     AD <──pede tíquete (só WinRM)───────┤
                                          servidor <──conexão + comando──┘
```

1. A IA lista os acessos liberados para ela: nome, sistema e descrição.
2. Ela pede um comando, com o motivo.
3. A pessoa vê servidor, comando inteiro, IA e motivo, e aprova ou recusa.
4. O executor lê a credencial no cofre e conecta: no SSH, com a chave do usuário local; no WinRM, com um tíquete que obtém do AD e apaga no fim.
5. A IA recebe código de saída, saída e erro, já filtrados.

### Executor
- Contêiner próprio, sem porta aberta. Fica em `internal` e numa rede nova, `acessos`, a única com saída para os servidores. A API não entra nela, mas isso não basta: a API já está em `edge`, que tem saída. O firewall da máquina precisa barrar, por origem, tudo que não venha do executor.
- Busca os pedidos no Postgres com um papel próprio: lê os aprovados e grava o resultado, nada mais. Confere de novo aprovação, validade, liberação da IA e token antes de conectar.
- SSH: cliente OpenSSH, só com chave, como usuário local, sem repassar o agente nem abrir túnel. A identidade do servidor é cadastrada e conferida; se mudar, não conecta.
- WinRM: Kerberos sobre HTTPS (5986), com certificado conferido pela CA do domínio. Sem recuo para NTLM ou HTTP.
- Limites: 60 s por comando, 64 KB de saída, um comando por vez em cada servidor. Queda no meio vira "resultado desconhecido" e **nunca repete sozinho**.
- Se o AD recusar a senha uma vez, a conta fica suspensa no Lastro até alguém corrigir, para não bloqueá-la no domínio.

### Credencial
- Fica num mount próprio do cofre, `maquinas/`. A API só grava; o executor só lê. São duas políticas e duas credenciais do cofre.
- **SSH:** o Lastro gera **um par de chaves para todos os servidores**. A parte privada fica só no cofre. A pública fica no Postgres, e a tela a mostra dentro de um comando pronto para instalar no usuário local. Uma por servidor não traria ganho: o servidor só recebe a pública, e quem invade o executor leria todas do mesmo jeito.
- **Troca da chave:** o Lastro gera a nova, a pessoa a instala, e a antiga só sai depois que a nova entrar em todos os servidores.
- **WinRM:** uma pessoa digita a senha da conta do AD na tela. Não há rota que a mostre.
- A impressão da senha entra no filtro que já protege o texto e as respostas entregues às IAs. Senha que o filtro não protege (curta, por exemplo; ver [segurança](seguranca.md)) é recusada no cadastro. Saída e erro passam pelo filtro antes de serem gravados.

### Permissão e aprovação
- Poder novo, `acessos`, para cadastrar servidores, liberar IAs e aprovar. Nenhum token alcança essas rotas. Cadastrar, liberar e aprovar pedem a senha da pessoa (vale 10 minutos, como hoje).
- Cada servidor é liberado para cada IA, um a um. Começa sem nenhum.
- Uma aprovação vale para um pedido, uma vez, por 10 minutos. Ela fica presa à versão do cadastro (endereço, porta, identidade do servidor, usuário e credencial) e ao comando: nada disso muda depois de gravado, o banco impede. Mudar o cadastro do servidor cancela os pedidos abertos e os comandos liberados dele.
- O executor reserva e consome a aprovação numa só transação, **antes** de conectar. Dois executores ou um reinício nunca usam a mesma duas vezes.
- A tela mostra caracteres invisíveis e de controle por extenso. O motivo aparece como "a IA disse".
- **Comandos liberados:** a pessoa pode deixar comandos exatos sem aprovação, por servidor e IA. Sem curingas nem partes variáveis.
- O endereço vem só do cadastro, nunca de uma página ou da IA.
- Desligado com `AUTH_MODE=none`: ali um programa local pode agir como a pessoa.

### Registro
- A auditoria grava pedido, aprovação ou recusa, início e fim, com IA, pessoa, servidor e hash do comando. Sem essa gravação, não executa.
- O comando fica na tabela de pedidos. A saída é apagada após 24 h. Comando com senha cadastrada é recusado.

### Rotas e ferramentas
| Quem | Rota | MCP |
| --- | --- | --- |
| IA | `GET /acessos` | `listar_acessos` |
| IA | `POST /acessos/{id}/pedidos` | `executar` |
| IA, só os próprios | `GET /pedidos-de-acesso/{id}` | `resultado` |
| pessoa | cadastro, liberação, aprovar e recusar | não tem |

`executar` espera alguns segundos; sem aprovação ainda, devolve o número do pedido. As ferramentas entram no servidor MCP local já planejado para a memória.

## O que precisa existir na rede
- O Lastro no servidor separado, com HTTPS e login. A IA não pode ter nele terminal, arquivos nem Docker, e **ele não é cadastrado como destino**: com isso ela poderia ler `segredos/`.
- Linux: um usuário local só para o Claude em cada servidor, sem `sudo`, com a chave pública instalada e aceita só a partir do IP do Lastro (`from=` e `restrict` no `authorized_keys`).
- Windows: conta do Claude no AD exclusiva para isso, sem ser administradora de domínio, no grupo Remote Management Users só dos servidores escolhidos.
- WinRM com HTTPS e certificado da CA do domínio.
- DNS do domínio e relógios sincronizados, para o WinRM.

## Limites aceitos
- Esconder a senha não limita o estrago de um comando aprovado. Quem limita é o direito do usuário local ou da conta no AD.
- Quem invade a API não lê credencial já guardada, mas vê a que for cadastrada enquanto estiver lá e pode forjar um pedido aprovado. Quem invade o executor lê todas.
- A saída vai para a IA e pode trazer dado pessoal ou segredo não cadastrado. O filtro não pega senha transformada, em base64 por exemplo.
- A saída é texto de fora: pode conter instruções falsas. Chega à IA marcada como informação.
- A rede `acessos` do Docker não filtra destinos. O firewall da máquina deve permitir só AD, DNS e as portas 22 e 5986 dos servidores.

## Decisões técnicas minhas, a confirmar
- **Executor em Rust**, como o resto. Para WinRM, a candidata é `winrm-rs` com Kerberos, ainda nova. A etapa 3 a testa; se falhar, só o executor passa a usar `pypsrp`, em Python, a biblioteca do Ansible.
- **Fila no Postgres**, em vez de um serviço HTTP: nada novo escutando na rede.

## Ordem
1. Banco, cofre e executor com SSH, testados contra um contêiner Linux. **Feita** (`testes/acessos.sh`).
2. Tela de cadastro, liberação e aprovação.
3. **Prova técnica descartável do WinRM:** Kerberos sobre HTTPS contra um Windows de teste no domínio, não de produção.
4. WinRM no executor.
5. Ferramentas MCP e comandos liberados.
6. Auditoria de segurança antes de instalar.

## Aceite
1. Com uma chave e uma senha de teste conhecidas, uma busca por elas não acha nada em respostas da API, logs, `docker inspect`, argumentos de processo, banco e servidor de destino.
2. A credencial da API no cofre recebe 403 ao ler `maquinas/`; a do executor recebe 403 ao gravar e ao ler `segredos/`.
3. IA sem liberação recebe a mesma resposta de servidor inexistente.
4. Pedido sem aprovação e fora dos comandos liberados, vencido, recusado, já usado, alterado ou de token revogado não executa.
5. Chave SSH trocada, certificado inválido e servidor que só oferece NTLM não conectam.
6. Token de IA ou de pessoa recebe 403 em cadastro, liberação e aprovação.
7. Matar o executor durante um comando não o executa de novo.
8. Uma recusa do AD gera uma única tentativa de entrada.
9. Sem auditoria disponível, nada executa.
10. Trocar o endereço ou a credencial depois da aprovação impede a execução.
11. Dois executores disputando o mesmo pedido: só um conecta.
12. De dentro do contêiner da API não se chega às portas 22 e 5986 dos servidores.

## Etapa 1: como ficou
Migração `0017`, `lastro executor`, serviço `executor` (perfil `acessos`, exige o perfil `cofre`), `infra/acessos.sh` e `testes/acessos.sh`. `infra/instalar.sh` prepara tudo quando `COMPOSE_PROFILES` tem `acessos`.

O que o desenho não dizia, ou ficou diferente:
- **As regras do pedido estão no banco** (gatilhos), e o executor só chama quatro funções: reservar, concluir, marcar abandonados e apagar saída velha. Ele não lê nem grava tabela, exceto `segredos.impressoes`.
- **O filtro obriga o executor a ler a chave HMAC e as impressões.** Quem invade o executor pode testar palpites de senha cadastrada sem o limite de tentativas da API.
- **Qualquer mudança no cadastro** (nome e descrição inclusive) muda a versão e cancela os pedidos abertos. Retirar a liberação cancela os pendentes e aprovados daquela IA no servidor.\n- **A API não executa:** um gatilho deixa o papel dela só aprovar, recusar ou cancelar, e nada em pedido em andamento.\n- **A saída é limpa antes do filtro e do banco:** saem as sequências de terminal e os controles (fica `\\n` e `\\t`; `\\r` vira quebra de linha). O filtro olha também a senha colada a uma sequência ou partida por um byte solto. Continua não pegando senha transformada, inclusive saída que não seja UTF-8 com senha acentuada.\n- **Restaurar uma cópia** para o executor e encerra os pedidos restaurados: pendente e aprovado viram `cancelado`, em andamento vira `desconhecido`.
- **A API só cria em `maquinas/`**, sem `update`: um caminho nunca é sobrescrito, e trocar a chave é apontar o cadastro para outro. A troca de senha do WinRM vai precisar rever isto.
- **Ainda não existe o poder `acessos`.** O banco só exige que quem decide e libera seja uma pessoa ativa; o poder e o pedido de senha chegam com as rotas. A chave pública para instalar no servidor também não é guardada: chega com a tela.
- **Saída retida inteira**, sem recorte, quando tem senha cadastrada ou chave de formato conhecido, ou quando o filtro falha.
- **64 KB valem para a saída e para o erro, cada um.** Passados 60 s, ou se o executor parar, o estado é `desconhecido`: o comando **pode continuar rodando no servidor**, e o próximo já pode começar.
- Código 255 do `ssh` só vira `falhou` quando o registro dele mostra que o comando não foi enviado (identidade trocada, sem conexão, chave recusada). Enviado, é `desconhecido`: a conexão pode ter caído, ou o comando saiu com 255.
- **Cada executor roda um comando por vez**, em qualquer servidor. Para rodar em paralelo, `--scale executor=N`.
- A saída é apagada pelo executor: com ele parado, fica no banco até ele voltar. Cópias de segurança feitas antes a guardam pelo tempo de retenção delas.
- O Compose não filtra destinos: o firewall da máquina continua por fazer, como nos [limites aceitos](#limites-aceitos).
