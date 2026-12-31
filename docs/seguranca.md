# Segurança e limites

Para relatar uma falha, veja o [README](../README.md#10-como-relatar-uma-falha-de-segurança).

- **HTTP em `localhost`:** o navegador não separa cookie por porta. Outro servidor web deste computador, aberto em `localhost`, recebe o cookie da sessão. Se isso importa, use `LASTRO_HOST=lastro.localhost` ou `LASTRO_TLS=sim`.
- **Proxy ou túnel na frente:** as recusas de `none` e de HTTP olham o `.env`. Quem publicar um Lastro "de loopback" por proxy, túnel ou outro arquivo do Compose o expõe sem código de instalação e, em `none`, sem senha.
- **AD não testado de verdade.** A ligação com o AD foi conferida só contra um servidor simulado.
- **Quem invade a API lê o cofre.** É um risco aceito do desenho.
- **Chave do cofre:** sem `segredos/chave_unseal` os dados são perdidos; guarde uma cópia fora da máquina. A chave de recuperação não a substitui, mas permite gerar um token root novo (`infra/iniciar-cofre.sh` faz isso quando falta uma credencial).
- **Filtro de senhas:** não protege senha com menos de 8 caracteres, com menos de 4 entre a primeira e a última letra ou número, ou com mais de 8 pedaços; o cadastro avisa (`protegida: false`) e não procura no histórico. Não decodifica entidades HTML nem escapes de Markdown.
- **Filtro de chaves:** reconhece só formatos com marca própria: OpenAI e Anthropic (`sk-`), Stripe, GitHub, GitLab, AWS (`AKIA`, `ASIA`), Google, Slack, Hugging Face, npm, Vault (`hvs.`), OpenBao (`s.`), age, JWT, chave privada em PEM ou PGP e o token do próprio Lastro. Chave sem marca, como o segredo da AWS, passa. Exemplo evidente (`ghp_xxxx`) não é barrado, mas um JWT de exemplo é. Página antiga que já tem uma chave continua legível, inclusive para as IAs que a alcançam, mas só aceita edição ou restauração sem ela, e barra a exportação do grupo.
- **Palpites:** o limite de recusas reduz, mas não elimina, a chance de alguém com login deduzir uma senha testando textos. Acompanhe `texto.barrado` na auditoria.
- **Segredos antigos.** Revisões que já tinham `||valor||` escrito antes desta versão continuam em claro.
- **`LDAP_GRUPO_ADMIN`** cria a equipe Administradores com o vínculo pendente: a conta de emergência confirma o grupo antes de ele valer.
- **Sessões** ficam em memória: duram 8 horas e caem se a API reiniciar. Os contadores de tentativas também.
- **Auditoria do banco:** quem for dono das tabelas ou superusuário pode desligar os triggers. A verificação não detecta a remoção das últimas linhas nem uma cadeia inteira refeita.
- **Auditoria do cofre:** fica no volume `bao_auditoria`, com os valores em HMAC. **Se não puder ser gravada, o cofre para de responder.** O próprio contêiner a gira ao passar de 10 MB e guarda os 10 arquivos anteriores (`AUDITORIA_MAXIMO`, em bytes, e `AUDITORIA_GUARDAR` no `.env`); **o mais antigo é apagado**, então copie para fora o que precisar reter por mais tempo. Com menos de 512 MB livres, o aviso aparece em `docker compose logs openbao` e no fim de `infra/copia.sh agora`.
- A API e o OpenBao conversam em HTTP dentro da rede `internal`.
- Apagar `segredos/` mantendo os volumes deixa banco e cofre inacessíveis.
