# Instalação e configuração

O [README](../README.md#início-rápido) traz o início rápido. Aqui estão os modos de entrada, os perfis, o cofre, o AD e as imagens.

## Como se entra

| Variável no `.env` | Valores | Sem valor |
| --- | --- | --- |
| `AUTH_MODE` | `local`, `ldap` (AD e conta de emergência), `both`, `none` (sem login) | `local`; com `LDAP_URL`, `both` |
| `LASTRO_TLS` | `sim` (HTTPS) ou `nao` (HTTP) | `sim` |
| `LASTRO_IMAGEM` | etiqueta da imagem, para uma segunda instalação na mesma máquina | `lastro:0.1.0` |

`none` e `LASTRO_TLS=nao` só sobem com `ENDERECO_BIND` em `127.0.0.1` ou `::1` **e** `LASTRO_HOST` igual a `localhost` ou `*.localhost`. VPN não conta como este computador. Para mudar, edite o `.env` e rode `docker compose up -d`.

**Primeiro acesso.** Sem nenhuma conta (e sem AD), o endereço abre **Criar sua conta**. Fora deste computador a tela pede também o código de instalação, que só aparece em `docker compose logs api` e muda a cada reinício. Criada a conta, a rota deixa de existir.

**Sem login (`none`).** A página abre já como o Administrador local mais antigo. Mostrar senha e mudar permissão continuam pedindo a senha da conta. **Qualquer programa deste computador, inclusive uma IA, pode agir como você**, e ler e escrever tudo o que você lê e escreve.

## Perfis

O código, o Compose e o banco são os mesmos; muda o `.env` (veja [.env.example](../.env.example)).

| | Pessoal | Servidor |
| --- | --- | --- |
| Endereço | `http://localhost` (instalação nova), só loopback | `ENDERECO_BIND` e `LASTRO_HOST` da sua rede |
| Entrada | conta local, ou sem login (`AUTH_MODE=none`) | AD por LDAPS (`LDAP_*`) e conta local de emergência |
| Cofre | ligado na instalação nova; pode ser desligado | ligado |

**O login da conta local não pode existir no AD.** Com o mesmo login, a pessoa do AD não consegue entrar.

**Senha da conta local:** troque pelo painel, em **Trocar senha** (ao lado de Sair). As outras sessões da conta caem. O banco guarda só o hash, e ele vale enquanto `segredos/conta_local` for o mesmo arquivo. **Esqueceu a senha?** Rode `infra/conta-local.sh <login>`: o arquivo novo volta a valer.

**Cofre:** a instalação nova por `infra/instalar.sh` já o liga. Para ligar numa que não tem, ponha `COMPOSE_PROFILES=cofre` no `.env`, rode `docker compose up -d` e, uma vez, `infra/iniciar-cofre.sh`. Sem ele, as rotas de segredos respondem 503 e o resto funciona. Com o perfil fora do `.env`, o `docker compose down` não alcança o contêiner do cofre: use `--profile cofre`.

**AD:** além das variáveis, ponha a senha da conta de leitura em `segredos/senha_ldap` e a CA do domínio (PEM) em `segredos/ldap_ca`. A API confere as contas a cada 5 minutos; AD fora do ar não desativa ninguém.

**Imagens:** `ANEXO_MAX_MB` limita cada imagem em MiB (padrão 10, máximo 64). `ANEXOS_TOTAL_MB` limita o armazenamento em MiB (padrão 5000).
