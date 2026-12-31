#!/usr/bin/env bash
# Roteiro curl contra o Compose de pé. LOGIN e SENHA são da conta local; COFRE=1 se o perfil
# cofre está ligado. Cria um documento (e um segredo) de teste, que ficam no banco.
set -euo pipefail
: "${SENHA:?defina SENHA}"
export LOGIN=${LOGIN:-local} SENHA
URL=${URL:-https://lastro.localhost}
CANAL=${CANAL:-1} # onde os documentos de teste são criados
jar=$(mktemp)
trap 'rm -f "$jar"' EXIT
csrf=

pedir() { # esperado método rota [corpo]
  local saida status
  saida=$(printf '%s' "${4-}" | curl -ksS -b "$jar" -c "$jar" -X "$2" ${csrf:+-H "x-csrf: $csrf"} \
    ${4+-H 'content-type: application/json' --data-binary @-} -w '\n%{http_code}' "$URL/api$3")
  status=${saida##*$'\n'}
  corpo=${saida%$'\n'*}
  [[ $status == "$1" ]] || { echo "FALHOU: $2 $3 esperava $1, veio $status: $corpo" >&2; exit 1; }
  echo "ok   $status $2 $3"
}
campo() { python3 -c 'import json,sys; v=json.load(sys.stdin)
for k in sys.argv[1].split("."): v=v[int(k)] if isinstance(v,list) else v[k]
print(v)' "$1" <<< "$corpo"; }

pedir 401 GET /sessao
pedir 200 POST /sessao/local "$(python3 -c 'import json,os; print(json.dumps({"login":os.environ["LOGIN"],"senha":os.environ["SENHA"]}))')"
csrf=$(campo csrf)
pedir 200 GET /sessao
token=$csrf; csrf=
pedir 403 POST /documentos '{"canal_id":'"$CANAL"',"tipo":"doc","titulo":"t","conteudo":"c"}'
csrf=$token

pedir 201 POST /documentos '{"canal_id":'"$CANAL"',"tipo":"runbook","titulo":"Roteiro de teste","conteudo":"porta 80\n[[Rede]]\n"}'
id=$(campo id)
pedir 201 POST /documentos/$id/revisoes '{"base_numero":1,"titulo":"Roteiro de teste","conteudo":"porta 443\n[[Rede]]\n"}'
pedir 409 POST /documentos/$id/revisoes '{"base_numero":1,"titulo":"Roteiro de teste","conteudo":"outra"}'
[[ $(campo atual.numero) == 2 ]]
pedir 200 GET "/documentos/$id/diff?de=1&ate=2"
[[ $(campo linhas_mais) == 1 ]]
pedir 201 POST /documentos/$id/restaurar '{"numero":1,"base_numero":2}'
pedir 200 GET /documentos/$id
[[ $(campo numero) == 3 && $(campo conteudo) == 'porta 80'* ]]
pedir 200 GET "/documentos?q=roteiro"
pedir 200 GET /documentos/$id/revisoes
pedir 200 GET "/feed?limite=5"
pedir 200 GET /auditoria
pedir 200 GET /usuarios
pedir 404 GET /nao-existe

if [[ ${COFRE:-0} == 1 ]]; then
  valor="Roteiro-$RANDOM-$RANDOM:x=1"
  # Escrita antes do cadastro: o filtro não barra, e o cadastro tem de apontá-la.
  pedir 201 POST /documentos "{\"canal_id\":$CANAL,\"tipo\":\"doc\",\"titulo\":\"Anterior\",\"conteudo\":\"era $valor\"}"
  anterior=$(campo id)
  pedir 201 POST /segredos "{\"rotulo\":\"teste\",\"tipo\":\"senha\",\"grupo_leitura\":\"ti\",\"valor\":\"$valor\"}"
  s=$(campo id)
  [[ $(campo placeholder) == "{{secret:$s}}" && $(campo encontrada_em.0.documento_id) == "$anterior" ]]
  pedir 200 GET /segredos
  [[ $corpo != *"$valor"* ]]
  pedir 428 POST /segredos/$s/revelar
  pedir 204 POST /sessao/confirmar "$(python3 -c 'import json,os; print(json.dumps({"senha":os.environ["SENHA"]}))')"
  pedir 200 POST /segredos/$s/revelar
  [[ $(campo valor) == "$valor" ]]
  pedir 422 POST /documentos "{\"canal_id\":$CANAL,\"tipo\":\"doc\",\"titulo\":\"t\",\"conteudo\":\"use $valor\"}"
  pedir 200 PUT /segredos/$s/valor '{"valor":"Trocada-12345-abc"}'
  pedir 200 POST /segredos/$s/revelar
  [[ $(campo valor) == Trocada-12345-abc ]]
else
  pedir 503 GET /segredos
  pedir 503 POST /segredos '{"rotulo":"r","tipo":"senha","grupo_leitura":"ti","valor":"Qualquer-123"}'
fi

pedir 204 DELETE /sessao
pedir 401 GET /sessao

# Endereço forjado não escapa do limite: o Caddy reescreve o X-Forwarded-For.
for i in 1 2 3 4 5 6; do
  status=$(curl -ksS -o /dev/null -w '%{http_code}' -H "x-forwarded-for: 192.0.2.$i" -H 'content-type: application/json' \
    -d '{"login":"ninguem","senha":"errada"}' "$URL/api/sessao/local")
done
[[ $status == 429 ]] || { echo "FALHOU: limite de tentativas, veio $status" >&2; exit 1; }
echo "ok   429 com X-Forwarded-For forjado"
echo "Roteiro completo."
