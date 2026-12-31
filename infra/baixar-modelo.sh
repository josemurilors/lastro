#!/usr/bin/env bash
# Baixa o modelo de vetores uma vez para o volume, num contêiner temporário com saída.
# O serviço `modelo` não tem saída. Uso: infra/baixar-modelo.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# Cria o contêiner parado (e o volume, com os rótulos do Compose).
docker compose --profile vetores create modelo
id=$(docker compose --profile vetores ps -aq modelo)
imagem=$(docker inspect -f '{{.Config.Image}}' "$id")
volume=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/modelos"}}{{.Name}}{{end}}{{end}}' "$id")

docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges:true --tmpfs /tmp \
  -e HOME=/tmp -e OLLAMA_MODELS=/modelos -v "$volume:/modelos" --entrypoint /bin/sh "$imagem" -c '
    ollama serve >/dev/null 2>&1 &
    for _ in $(seq 30); do ollama list >/dev/null 2>&1 && break; sleep 1; done
    ollama pull "$1"
  ' baixar "${MEMORIA_MODELO:-embeddinggemma}"

echo "Pronto. Ponha MEMORIA_MODELO_URL=http://modelo:11434 no .env e rode: docker compose --profile vetores up -d"
