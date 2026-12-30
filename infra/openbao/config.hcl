# Raft de um nó: o backend `file` saiu no OpenBao 2.7.
storage "raft" {
  path    = "/openbao/file"
  node_id = "lastro"
}

# Sem TLS: só a rede `internal` alcança o cofre.
listener "tcp" {
  address     = "0.0.0.0:8200"
  tls_disable = true
}

# Valores sensíveis saem como HMAC (sem log_raw). Se não conseguir gravar, o OpenBao para de responder.
audit "file" "principal" {
  options = {
    file_path = "/openbao/logs/auditoria.log"
  }
}

seal "static" {
  current_key_id = "1"
  current_key    = "file:///run/secrets/chave_unseal"
}

api_addr     = "http://openbao:8200"
cluster_addr = "http://openbao:8201"
ui           = false
