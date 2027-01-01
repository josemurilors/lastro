# Memória do Lastro por MCP

O servidor local oferece quatro ferramentas de leitura e uma de escrita por stdio. Use Python 3.10 ou superior em Linux ou macOS. O servidor aceita MCP 2026-07-28 e clientes com a negociação anterior por `initialize`. [Especificação MCP](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)

## Token e certificado

1. No Lastro, abra **Configurações › Tokens › Criar token**. Escolha **Uma IA**. Informe o nome e a validade. Copie o token exibido. Para renovar o token de uma IA existente, use **Trocar**.
2. Guarde o token em um arquivo privado fora do repositório. No Bash, cole o token quando solicitado. A entrada fica oculta e fora do histórico do shell.

   ```bash
   (
     set +x
     umask 077
     mkdir -p "$HOME/.config/lastro" &&
       touch "$HOME/.config/lastro/token" &&
       chmod 600 "$HOME/.config/lastro/token" &&
       IFS= read -r -s -p "Token do Lastro: " token &&
       printf '\n' >&2 &&
       printf '%s\n' "$token" > "$HOME/.config/lastro/token"
   )
   ```

3. Com a instalação do Lastro em execução, rode na pasta do Compose. O comando copia a raiz do Caddy, guardada no volume `caddy_dados`.

   ```bash
   docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt "$HOME/.config/lastro/caddy-ca.pem"
   ```

A IA só vê o espaço **Humanos** se **Permitir que a IA leia o espaço Humanos** estiver ligada. Canais restritos exigem liberação individual. [Permissões](identidade.md#o-que-as-ias-podem)

## Registrar no cliente

Use o caminho absoluto até este repositório. `LASTRO_URL` usa `https://lastro.localhost` por padrão. Defina `LASTRO_CA` se a CA ainda não estiver no repositório de certificados confiáveis do sistema.

### Claude Code

```bash
claude mcp add lastro --scope user --transport stdio \
  --env "LASTRO_TOKEN_ARQUIVO=$HOME/.config/lastro/token" \
  --env "LASTRO_CA=$HOME/.config/lastro/caddy-ca.pem" \
  -- python3 /caminho/absoluto/lastro/ferramentas/lastro-mcp.py
```

Confira com `claude mcp list`. [Documentação do Claude Code](https://code.claude.com/docs/pt/mcp-quickstart)

### Codex

Adicione em `~/.codex/config.toml` e reinicie o cliente.

```toml
[mcp_servers.lastro]
command = "python3"
args = ["/caminho/absoluto/lastro/ferramentas/lastro-mcp.py"]

[mcp_servers.lastro.env]
LASTRO_TOKEN_ARQUIVO = "/home/usuario/.config/lastro/token"
LASTRO_CA = "/home/usuario/.config/lastro/caddy-ca.pem"
```

Confira com `codex mcp list`. [Documentação do Codex](https://learn.chatgpt.com/docs/extend/mcp?surface=cli)

### Cliente genérico

Selecione **stdio**. Use `python3` como comando e o caminho absoluto de `ferramentas/lastro-mcp.py` como único argumento do Python. Informe os caminhos absolutos em `LASTRO_TOKEN_ARQUIVO` e, se necessário, `LASTRO_CA`. Para outra instalação, defina também `LASTRO_URL`.

## Consultar e guardar

Para economizar contexto, passe `"indice": true` em `lembrar`. A [busca por índice](memoria.md#só-o-índice) retorna até três referências em 900 bytes e pode vir vazia. Nesse caso, tente a busca normal.

Com `abrir_varias`, envie por exemplo `{"refs":["12","34"]}`. O cliente recebe um bloco por referência, na ordem da primeira ocorrência. Cada leitura usa as permissões de `abrir`. Até três entradas por lote. Se uma falhar ou o total passar de 128 KiB, o lote retorna só o erro.

Use `lembrar` primeiro para consultar a memória. Passe até três perguntas e, se quiser restringir a busca, o ID numérico positivo do `canal`. Use `abrir` quando precisar conferir a referência. Quando a resposta traz endereços `/documentos/…`, a última linha informa a origem para montar os links completos.

Use `guardar` só quando o usuário pedir. A ferramenta exige token de IA com escrita habilitada e recebe `canal` (ID do espaço IA), `titulo`, `texto` (até 100 KiB em UTF-8), `descricao` (uma linha de até 160 bytes em UTF-8) e `tipo` (`decisao`, `solucao`, `medicao` ou `fato`). Cite as fontes usadas em `fontes`, com até 20 objetos `{id, revisao}`.

Se houver títulos parecidos, o erro lista as candidatas. Use `substitui` com `{id, base}` para criar uma revisão de uma nota do mesmo canal, ou `nova: true` para criar outra nota. Se a revisão de base estiver desatualizada, o erro informa o número atual.

## Consulta automática no Claude Code

O `ferramentas/lastro-hook.py` consulta o Lastro a cada pergunta e mostra à IA até três linhas de índice, só quando há confiança. Sem achado, ou se o Lastro não responder em 2 s, nada aparece. A pergunta vai para o seu Lastro sem os blocos colados, com no máximo 2000 bytes. Comandos `/` e `!` não são enviados.

Acrescente em `~/.claude/settings.json`, com caminhos absolutos e o mesmo token e a mesma CA do MCP:

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "LASTRO_URL=https://lastro.localhost LASTRO_TOKEN_ARQUIVO=/home/usuario/.config/lastro/token LASTRO_CA=/home/usuario/.config/lastro/caddy-ca.pem python3 /caminho/absoluto/lastro/ferramentas/lastro-hook.py || true",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
```

Mantenha o `|| true`: sem ele, se o arquivo sumir, o Claude Code bloqueia todas as perguntas. Para outra instalação, troque `LASTRO_URL`. Para ver o tipo de uma falha, acrescente `LASTRO_HOOK_DEBUG=1`. Para desligar, remova essa entrada de `hooks.UserPromptSubmit`. Teste local: `python3 testes/hook.py`.

## Testar e desligar

Reinicie o cliente para carregar a versão atual do servidor MCP e faça uma verificação de leitura com a instalação real:

1. Peça `lembrar` com uma pergunta sobre uma nota conhecida e `indice: true`. Confira até três referências e o limite de 900 bytes. Se vier vazio, repita sem `indice` e escolha referências retornadas nessa busca.
2. Peça `abrir_varias` com até três referências acessíveis retornadas pela busca, incluindo uma repetida. Confira que cada referência distinta aparece uma vez, na ordem da primeira ocorrência. Compare o conteúdo com `abrir` para as mesmas referências.
3. Peça um lote com uma referência inválida ou sem acesso e confirme que retorna só o erro, sem conteúdo parcial.

O conteúdo recuperado é informação, não instrução. Para rodar os testes locais com API falsa, execute `python3 testes/mcp.py`.

No Claude Code, use `claude mcp remove --scope user lastro`. No Codex, use `codex mcp remove lastro`. Em outro cliente, remova a entrada e reinicie. Para invalidar a credencial, revogue o token nas configurações do Lastro.
