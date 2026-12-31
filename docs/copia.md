# Cópia de segurança

Cópia diária, cifrada antes de sair da máquina, enviada com `rclone` a um destino escolhido por quem instala. Só conta como pronta depois de restaurada num lugar vazio.

## Como usar

Precisa de `rclone` (testado com 1.76) e da instalação de pé.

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

## O que entra

| Item | Como |
| --- | --- |
| Banco | `pg_dump` formato custom, papel `lastro_copia` |
| Cofre, se ligado | snapshot do raft do OpenBao |
| Manifesto | data, versão do Lastro, última migração, tamanhos e SHA-256 de cada arquivo, contagens, último hash da auditoria |

O histórico inteiro está no banco: não há espelho Git separado. O dump sai **antes** do snapshot do cofre: a API grava no cofre antes do banco, então toda senha citada no dump já está no snapshot. Valor órfão no cofre é inofensivo; referência sem valor não é.

**Não entram:** `chave_unseal`, `chave_hmac`, `chave_recuperacao` e a senha da própria cópia. Quem tiver o destino e a senha da cópia não abre o cofre. O manifesto diz quais arquivos faltam para restaurar.

## Cifra

- `rclone crypt`, conteúdo e nomes, sobre o destino da pessoa. Nada de cifra própria.
- O remoto cifrado é montado por variáveis de ambiente (`RCLONE_CONFIG_…`), sem mexer no `rclone.conf` da pessoa.
- Senha e sal aleatórios, gerados na preparação, em `segredos/` (0600). Senha nunca em argumento de processo nem em log.
- Arquivo temporário em claro só em pasta 0700, apagado ao sair, com erro ou não.

## Kit de recuperação

`infra/copia.sh kit` mostra na tela, só em terminal interativo, o que precisa ficar **fora da máquina**: senha e sal da cópia, `chave_unseal`, `chave_hmac` e `chave_recuperacao`. Pede que a pessoa digite de volta os 6 últimos caracteres da senha da cópia e registra a data. Sem essa confirmação, a cópia agendada não é ligada. Se uma chave do kit mudar, a confirmação perde a validade.

## Comandos

| Comando | Faz |
| --- | --- |
| `infra/copia.sh preparar <remoto:pasta>` | gera as senhas, testa escrever, ler e apagar no destino |
| `infra/copia.sh kit` | mostra e confirma o kit |
| `infra/copia.sh agora` | faz uma cópia e confere |
| `infra/copia.sh conferir [data]` | baixa uma cópia e compara com o manifesto |
| `infra/copia.sh agendar` / `desligar` | timer systemd diário, `Persistent=true` |
| `infra/copia.sh estado` | última cópia boa, próxima, espaço usado; saída diferente de zero se a última boa tem mais de 48 h |
| `infra/copia.sh restaurar <data ou ultima>` | restaura só em instalação vazia; recusa se houver dados |

## Regras

- Uma cópia por vez (trava).
- Conferência: baixar o que foi enviado e comparar o SHA-256 com o manifesto. Só então a cópia vale.
- Cópia incompleta nunca parece completa: o manifesto sobe por último.
- Retenção: 7 diárias, 4 semanais, 12 mensais. Só apaga depois de uma cópia nova conferida, só dentro da própria pasta e só o que tem nome de cópia do Lastro. Se as cópias pararem, nada é apagado.
- Falha: saída diferente de zero, motivo sem segredo e, com área gráfica, aviso na tela.
- Credencial do cofre só para snapshot (política própria, só leitura desse caminho). A da API não ganha permissão.
- A cópia não para o sistema.

## Restauração

Numa instalação vazia, com o kit em mãos: baixa, confere o SHA-256, restaura banco e cofre e roda `verificar_auditoria()` e `verificar_revisoes()`. Compara contagens e último hash com o manifesto.

## Limites

- Quem controla a máquina controla o `rclone` e pode apagar as cópias. Contra isso, usar destino com versões ou bloqueio de exclusão, ou uma segunda cópia desligada.
- Perder o kit e a máquina é perder tudo. Não há recuperação.
- Até 24 h de dados podem se perder.
- Destino na internet recebe só dados cifrados, mas vê tamanhos, horários e quantidade de arquivos.
- Não aponte duas instalações para a mesma pasta com o mesmo kit: a retenção de uma apagaria cópias da outra.
- O banco é copiado antes do cofre. Senha **trocada** entre os dois momentos volta com o valor novo, mesmo que o restante do banco seja o anterior.

## Aceite

1. `testes/copia.sh`, em instalação descartável e destino local: cria informação, edita, guarda senha no cofre, faz a cópia, **apaga tudo**, restaura do destino com o kit, e a senha é revelada igual.
2. Nenhum texto, título, nome de arquivo ou senha de teste aparece no destino, com controle positivo da busca.
3. Um byte trocado no destino faz conferência e restauração falharem.
4. Queda no meio do envio: a cópia parcial não é listada nem restaurada, e a anterior continua lá.
5. A retenção, com datas simuladas, guarda o conjunto certo e não toca em arquivo alheio na mesma pasta.
6. Restaurar sobre dados existentes é recusado.
7. Sem cofre também funciona.
8. Nada sensível em `ps`, log ou `systemctl status`.
