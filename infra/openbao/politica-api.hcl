# Sem delete, list nem metadata: a API só grava e lê o valor de um segredo conhecido.
path "segredos/data/*" {
  capabilities = ["create", "read", "update"]
}
# Credenciais dos servidores (docs/acesso-a-servidores.md): a API só cria. Não lê, e sem `update`
# um caminho já usado não é sobrescrito.
path "maquinas/data/*" {
  capabilities = ["create"]
}
