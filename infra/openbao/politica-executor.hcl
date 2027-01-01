# Única política do executor: lê as credenciais dos servidores, sem gravar, listar ou ler segredos/.
path "maquinas/data/*" {
  capabilities = ["read"]
}
