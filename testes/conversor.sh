#!/usr/bin/env bash
# Conversor de livros no contêiner real e a importação pela API (docs/importar-livros.md), numa
# instalação descartável.
# Requisitos: Python 3, curl e as duas imagens (docker compose --profile livros build).
set -euo pipefail
cd "$(dirname "$0")/.."
base=$(mktemp -d)
export COMPOSE_PROJECT_NAME=lastro-conversor COMPOSE_FILE=docker-compose.yml:portas.yml COMPOSE_PROFILES=cofre,livros
export LIVRO_MAX_MB=5
export LASTRO_IMAGEM=${LASTRO_IMAGEM:-lastro:0.1.0}
export LASTRO_CONVERSOR_IMAGEM=${LASTRO_CONVERSOR_IMAGEM:-lastro-conversor:0.1.0}

trap '(cd "$base/i" && docker compose down -v --remove-orphans > /dev/null 2>&1) || true; rm -rf "$base"' EXIT
ok() { echo "ok   $1"; }
morre() {
  echo "FALHOU: $1" >&2
  (cd "$base/i" && docker compose logs --no-color --tail 20 conversor) >&2 || true
  exit 1
}

mkdir "$base/i" "$base/f"
cp -r docker-compose.yml Caddyfile infra "$base/i/"
printf 'services:\n  caddy:\n    ports: !override ["127.0.0.1:18083:80", "127.0.0.1:18446:443"]\n' > "$base/i/portas.yml"

# Os arquivos de teste são montados aqui.
python3 -I - "$base/f" <<'PY'
import hashlib, sys, zipfile, zlib
from pathlib import Path

pasta = Path(sys.argv[1])

def pdf(nome, paginas, sumario=(), cifra=None):
    """paginas: listas de (y, tamanho, texto)."""
    objetos = {1: b"", 2: b"", 3: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"}
    def novo(corpo=b""):
        objetos[len(objetos) + 1] = corpo
        return len(objetos)
    folhas = []
    for linhas in paginas:
        ops = "".join(f"BT /F {t} Tf 72 {y} Td ({s}) Tj ET\n" for y, t, s in linhas).encode("cp1252")
        z = zlib.compress(ops)
        c = novo(b"<< /Length %d /Filter /FlateDecode >>\nstream\n" % len(z) + z + b"\nendstream")
        folhas.append(novo(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {c} 0 R /Resources << /Font << /F 3 0 R >> >> >>".encode()))
    extra = ""
    if sumario:
        raiz = novo()
        ids = [novo() for _ in sumario]
        for i, (titulo, pagina) in enumerate(sumario):
            viz = (f"/Prev {ids[i-1]} 0 R " if i else "") + (f"/Next {ids[i+1]} 0 R" if i + 1 < len(ids) else "")
            objetos[ids[i]] = f"<< /Title ({titulo}) /Parent {raiz} 0 R /Dest [{folhas[pagina-1]} 0 R /Fit] {viz} >>".encode("cp1252")
        objetos[raiz] = f"<< /Type /Outlines /First {ids[0]} 0 R /Last {ids[-1]} 0 R /Count {len(ids)} >>".encode()
        extra = f"/Outlines {raiz} 0 R"
    objetos[1] = f"<< /Type /Catalog /Pages 2 0 R {extra} >>".encode()
    kids = " ".join(f"{f} 0 R" for f in folhas)
    objetos[2] = f"<< /Type /Pages /Kids [{kids}] /Count {len(folhas)} >>".encode()
    trailer = "/Root 1 0 R"
    if cifra:
        # Manipulador padrão do PDF (V1 R2): basta o dicionário, o leitor para antes do texto.
        enchimento = bytes.fromhex("28bf4e5e4e758a4164004e56fffa01082e2e00b6d0683e802f0ca9fe6453697a")
        def rc4(chave, dados):
            s, j = list(range(256)), 0
            for i in range(256):
                j = (j + s[i] + chave[i % len(chave)]) % 256
                s[i], s[j] = s[j], s[i]
            i = j = 0
            saida = bytearray()
            for b in dados:
                i = (i + 1) % 256
                j = (j + s[i]) % 256
                s[i], s[j] = s[j], s[i]
                saida.append(b ^ s[(s[i] + s[j]) % 256])
            return bytes(saida)
        senha, permissoes = cifra
        usuario = (senha.encode() + enchimento)[:32]
        dono = rc4(hashlib.md5((b"dono" + enchimento)[:32]).digest()[:5], usuario)
        ident = b"0123456789abcdef"
        chave = hashlib.md5(usuario + dono + permissoes.to_bytes(4, "little", signed=True) + ident).digest()[:5]
        e = novo(f"<< /Filter /Standard /V 1 /R 2 /P {permissoes} /O <{dono.hex()}> /U <{rc4(chave, enchimento).hex()}> >>".encode())
        trailer += f" /Encrypt {e} 0 R /ID [<{ident.hex()}> <{ident.hex()}>]"
    saida, onde = bytearray(b"%PDF-1.5\n"), []
    for n in sorted(objetos):
        onde.append(len(saida))
        saida += b"%d 0 obj\n" % n + objetos[n] + b"\nendobj\n"
    xref = len(saida)
    saida += b"xref\n0 %d\n0000000000 65535 f \n" % (len(onde) + 1)
    saida += b"".join(b"%010d 00000 n \n" % o for o in onde)
    saida += f"trailer\n<< /Size {len(onde) + 1} {trailer} >>\nstartxref\n{xref}\n%%EOF\n".encode()
    (pasta / nome).write_bytes(saida)

def pagina(n, titulo=None):
    linhas = [(770, 9, "Cabecalho do livro")]
    if titulo:
        linhas.append((700, 22, titulo))
    linhas += [(640, 11, "Um texto de exemplo com acentuação e uma pala-"),
               (626, 11, f"vra partida no meio, na folha de número {n}."),
               (20, 9, str(n))]
    return linhas

livro = [pagina(1, "Primeiro"), pagina(2), pagina(3, "Segundo"), pagina(4)]
pdf("sumario.pdf", livro, [("Primeiro", 1), ("Segundo", 3)])
pdf("deduzido.pdf", livro)
pdf("misto.pdf", [pagina(1, "Primeiro")] + [[] for _ in range(9)])
pdf("senha.pdf", livro, cifra=("segredo", -4))
pdf("sem-copia.pdf", livro, cifra=("", -4 - 16))
pdf("escaneado.pdf", [[] for _ in range(3)])
# Poucos KB que viram milhões de trechos de texto: tem de parar no limite, não derrubar o serviço.
pdf("bomba.pdf", [[(700, 11, "abcdefghij")] * 3_000_000])
(pasta / "corrompido.pdf").write_bytes(b"%PDF-1.7\nisto nao e um pdf")
(pasta / "html.pdf").write_text("<!DOCTYPE html><html><body>oi</body></html>")
(pasta / "livro.md").write_text("# Um\ntexto\n# Dois\nmais\n")
(pasta / "grande.md").write_bytes(b"a" * (6 * 1024 * 1024))

def epub(nome, arquivos):
    with zipfile.ZipFile(pasta / nome, "w", zipfile.ZIP_DEFLATED) as z:
        for caminho, dados in arquivos.items():
            z.writestr(caminho, dados)

bom = {
    "mimetype": "application/epub+zip",
    "META-INF/container.xml": '<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>',
    "c.opf": '<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>',
    "a.xhtml": "<html><body><h1>Único</h1><p>texto do epub</p></body></html>",
}
epub("livro.epub", bom)
epub("bomba.epub", bom | {"a.xhtml": " " * (25 * 1024 * 1024)})
epub("fora.epub", bom | {"../fora": "x"})
epub("so-zip.epub", {"a.txt": "x"})
epub("dois.epub", bom | {
    "c.opf": '<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>',
    "a.xhtml": "<html><body><h1>Alfa</h1><p>começo do epub</p></body></html>",
    "b.xhtml": "<html><body><h1>Beta</h1><p>A zarabatana fica no armário azul.</p></body></html>",
})
(pasta / "tres.md").write_text("# Abertura\ncomeço\n# Meio\nO protocolo tartaruga usa a porta 4040.\n# Fim\nSenha: Isca-e2e-7731\n")
(pasta / "homonimo.md").write_text("# Abertura\noutro livro\n# Meio\noutro texto\n")
PY

cd "$base/i"
infra/preparar.sh > /dev/null
printf 'uma-senha-longa-de-teste\n%.0s' 1 2 | infra/conta-local.sh plantao > /dev/null 2>&1
docker compose up -d --no-build postgres openbao api conversor caddy > /dev/null 2>&1 || morre "compose não subiu"
saudavel() { [[ $(docker inspect -f '{{.State.Health.Status}}' "$(docker compose ps -q "$1")") == healthy ]]; }
for _ in $(seq 60); do saudavel api && saudavel conversor && break; sleep 2; done
saudavel api && saudavel conversor || morre "api ou conversor sem saúde"

# Só a API alcança o conversor: o pedido sai de dentro dela.
enviar() { # arquivo; status em $status, JSON em $corpo
  local f=$base/f/$1 resposta
  resposta=$({
    printf 'POST / HTTP/1.1\r\nHost: conversor\r\nContent-Length: %s\r\nConnection: close\r\n\r\n' "$(stat -c %s "$f")"
    cat "$f"
  } | docker compose exec -T api timeout 240 bash -c 'exec 3<>/dev/tcp/conversor/8081 4<&0; cat <&4 >&3 2>/dev/null & cat <&3' 2>/dev/null) || true
  status=$(head -1 <<< "$resposta" | awk '{print $2}')
  corpo=$(sed '1,/^\r$/d' <<< "$resposta")
}
certo() { # arquivo expressão-python sobre `r`
  enviar "$1"
  [[ $status == 200 ]] || morre "$1: status $status: $corpo"
  python3 -I -c 'import json,sys; r=json.load(sys.stdin); t=[c["titulo"] for c in r["capitulos"]]; assert '"$2"', r' \
    <<< "$corpo" || morre "$1: $corpo"
}
recusa() { # arquivo status trecho
  enviar "$1"
  [[ $status == "$2" && $corpo == *"$3"* ]] || morre "$1: esperado $2 com '$3', veio $status: $corpo"
}

certo sumario.pdf 't == ["Primeiro", "Segundo"] and not r["avisos"] and "palavra partida" in r["capitulos"][0]["texto"] and "acentuação" in r["capitulos"][0]["texto"] and "Cabecalho" not in str(r)'
certo deduzido.pdf 't == ["Primeiro", "Segundo"] and "deduzidos" in r["avisos"][0]'
certo livro.md 't == ["Um", "Dois"]'
certo misto.pdf 'r["avisos"][0].endswith(": 2 a 10")'
certo livro.epub 't == ["Único"] and r["capitulos"][0]["texto"] == "texto do epub"'
ok "os três formatos viram capítulos; PDF com e sem sumário"

recusa senha.pdf 422 "senha ou DRM"
recusa sem-copia.pdf 422 "senha ou DRM"
recusa escaneado.pdf 422 "OCR"
recusa corrompido.pdf 422 "corrompido"
recusa html.pdf 422 "não reconhecido"
recusa so-zip.epub 422 "não é um EPUB"
recusa fora.epub 422 "caminho"
recusa bomba.epub 422 "limite"
recusa grande.md 413 "tamanho"
recusa bomba.pdf 422 "memória"
ok "arquivos hostis e protegidos são recusados"
certo livro.md 't == ["Um", "Dois"]'
[[ $(docker inspect -f '{{.RestartCount}} {{.State.OOMKilled}}' "$(docker compose ps -q conversor)") == "0 false" ]] ||
  morre "o conversor reiniciou"
ok "o serviço segue de pé"

# O prazo mata o grupo: o pdftohtml não sobrevive ao processo que o abriu.
antes=$(date +%s)
docker compose exec -T conversor sh -c 'timeout -s KILL 1 sh -c "sleep 30; echo" | cat' || true
(($(date +%s) - antes < 10)) || morre "o neto sobreviveu ao prazo"
ok "prazo encerra o grupo de processos"

# De dentro do conversor: nem banco, nem cofre, nem internet, nem segredo.
alcanca() { docker compose exec -T conversor timeout 3 bash -c "exec 3<>/dev/tcp/$1/$2" > /dev/null 2>&1; }
ip_de() { docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "$(docker compose ps -q "$1")"; }
for alvo in "postgres 5432" "openbao 8200"; do
  read -r servico porta <<< "$alvo"
  [[ -n $(docker compose ps -q "$servico") ]] || morre "$servico não está de pé"
  alcanca "$servico" "$porta" && morre "alcançou $servico pelo nome"
  for ip in $(ip_de "$servico"); do
    alcanca "$ip" "$porta" && morre "alcançou $servico pelo endereço"
  done
done
alcanca 1.1.1.1 443 && morre "alcançou a internet"
alcanca 127.0.0.1 8081 || morre "o teste de alcance não funciona"
docker compose exec -T conversor sh -c '! test -e /run/secrets' || morre "há segredo montado"
[[ -z $(docker compose port conversor 8081 2> /dev/null | grep -v ':0$') ]] || morre "porta publicada"
ok "sem banco, cofre, internet, segredo ou porta publicada"
docker compose exec -T api sh -c '! command -v pdftohtml' > /dev/null || morre "a imagem da API ganhou o Poppler"
ok "a imagem da API não tem Poppler"

# O que escapa do grupo com `setsid` é encerrado depois da próxima conversão.
docker compose exec -T conversor sh -c 'setsid sleep 300 > /dev/null 2>&1 &'
dormindo() { docker compose exec -T conversor sh -c 'grep -xl sleep /proc/[0-9]*/comm 2> /dev/null || true'; }
[[ -n $(dormindo) ]] || morre "o órfão de teste não subiu"
certo livro.md 't == ["Um", "Dois"]'
[[ -z $(dormindo) ]] || morre "o órfão sobreviveu à conversão"
ok "processo que escapa com setsid morre depois da conversão"

# A API recusa quem vem do conversor, com o Host e o Origin que forjar; o healthcheck segue.
de_dentro() { # método caminho; a primeira linha da resposta
  docker compose exec -T conversor timeout 10 bash -c "exec 3<>/dev/tcp/api/8080 &&
    printf '$1 $2 HTTP/1.1\r\nHost: lastro.localhost\r\nOrigin: https://lastro.localhost\r\nX-Forwarded-For: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n' >&3 && head -1 <&3"
}
for alvo in "GET /healthz" "GET /api/config" "POST /api/sessao/aberta" "GET /"; do
  read -r metodo caminho <<< "$alvo"
  resposta=$(de_dentro "$metodo" "$caminho") || morre "o conversor nem conectou na API: o teste não vale"
  [[ $resposta == *" 403 "* ]] || morre "$alvo de dentro do conversor: $resposta"
done
saudavel api || morre "a API perdeu a saúde"
ok "a API recusa pedidos vindos do conversor"

# O gateway da rede interna é o próprio host: o que escuta em todas as interfaces aparece.
porta_host=18599
python3 -I -m http.server "$porta_host" --bind 0.0.0.0 --directory "$base/f" > /dev/null 2>&1 &
ouvinte=$!
sleep 1
gateway=$(docker network inspect -f '{{range .IPAM.Config}}{{.Gateway}}{{end}}' "${COMPOSE_PROJECT_NAME}_conversor")
if [[ -n $gateway ]] && alcanca "$gateway" "$porta_host"; then
  echo "AVISO: de dentro do conversor se alcança a porta $porta_host do host em $gateway"
else
  echo "info: de dentro do conversor não se alcança a porta $porta_host do host (gateway: ${gateway:-nenhum})"
fi
kill "$ouvinte"

# Pela API e pelo Caddy, como a tela fará (aceite 1, 3, 6 e 9).
api() { # método rota [opções do curl]; status em $status, JSON em $corpo
  local metodo=$1 rota=$2 resposta
  shift 2
  resposta=$(curl -sk --max-time 60 --resolve lastro.localhost:18446:127.0.0.1 -b "$base/cookies" -c "$base/cookies" \
    -X "$metodo" -H "x-csrf: ${csrf:-}" -w '\n%{http_code}' "$@" "https://lastro.localhost:18446/api$rota")
  status=${resposta##*$'\n'}
  corpo=${resposta%$'\n'*}
}
campo() { python3 -I -c 'import json,sys; r=json.load(sys.stdin); print('"$1"')' <<< "$corpo"; }
json() { api "$1" "$2" -H 'Content-Type: application/json' --data-binary "$3"; }
json POST /sessao/local '{"login":"plantao","senha":"uma-senha-longa-de-teste"}'
[[ $status == 200 ]] || morre "entrada: $status $corpo"
csrf=$(campo 'r["csrf"]')

importar() { # arquivo; id em $id, prévia em $corpo
  api POST "/importacoes?nome=$1" -H 'Content-Type: application/octet-stream' --data-binary "@$base/f/$1"
  [[ $status == 202 ]] || morre "envio de $1: $status $corpo"
  id=$(campo 'r["id"]')
  for _ in $(seq 120); do
    api GET "/importacoes/$id"
    [[ $(campo 'r["estado"]') == convertendo ]] || return 0
    sleep 1
  done
  morre "$1 não terminou"
}
aplicar() { # canal atualizar capítulos
  json POST "/importacoes/$id/aplicar" \
    "{\"grupo\":\"Estante\",\"canal\":\"$1\",\"atualizar\":$2,\"capitulos\":$3}"
}
sql() { docker compose exec -T postgres psql -XtAq -U postgres -d lastro -c "$1"; }
paginas() { sql "SELECT string_agg(titulo, '|' ORDER BY id) FROM documentos WHERE canal_id = $1"; }
lembra() { # pergunta trecho
  json POST /memoria/lembrar "{\"perguntas\":[\"$1\"]}"
  [[ $status == 200 && $corpo == *"$2"* ]] || morre "lembrar '$1': $status $corpo"
}

livro_na_estante() { # arquivo canal capítulos páginas-esperadas
  importar "$1"
  aplicar "$2" false "$3"
  [[ $status == 200 ]] || morre "aplicar $1: $status $corpo"
  canal=$(campo 'r["canal_id"]')
  [[ $(paginas "$canal") == "$4" ]] || morre "$1: páginas $(paginas "$canal")"
}
dois='[{"origem":0},{"origem":1}]'
tres='[{"origem":0},{"origem":1},{"origem":2}]'
livro_na_estante sumario.pdf PDF "$dois" 'Sobre o livro · PDF|Primeiro · PDF|Segundo · PDF'
livro_na_estante dois.epub EPUB "$dois" 'Sobre o livro · EPUB|Alfa · EPUB|Beta · EPUB'
livro_na_estante tres.md Markdown "$tres" 'Sobre o livro · Markdown|Abertura · Markdown|Meio · Markdown|Fim · Markdown'
lembra 'palavra partida' 'PDF'
lembra 'zarabatana armário' 'azul'
lembra 'protocolo tartaruga' '4040'
ok "os três formatos viram canal na ordem, e lembrar acha o trecho"

for ruim in senha.pdf corrompido.pdf so-zip.epub html.pdf; do
  importar "$ruim"
  [[ $(campo 'r["estado"]') == falhou && -n $(campo 'r["erro"]') ]] || morre "$ruim: $corpo"
done
api GET /sessao
[[ $status == 200 ]] || morre "a API parou de responder"
ok "arquivo ruim vira falha clara e a API segue"

contagem() { sql "SELECT (SELECT count(*) FROM canais), (SELECT count(*) FROM revisoes)"; }
antes=$(contagem)
importar tres.md
[[ $corpo != *Isca-e2e* && $corpo == *'"retiradas":[{'* ]] || morre "a prévia mostra o valor: $corpo"
aplicar Markdown false "$tres"
[[ $status == 409 && $(campo 'r["pode_atualizar"]') == True ]] || morre "mesmo nome: $status $corpo"
aplicar Markdown true "$tres"
[[ $status == 200 && $(campo 'r["novas"] + r["atualizadas"]') == 0 && $(contagem) == "$antes" ]] ||
  morre "atualizar com o mesmo arquivo mudou algo: $status $corpo"
importar homonimo.md
aplicar Markdown true "$dois"
[[ $status == 409 && $(campo 'r["pode_atualizar"]') == False && $(contagem) == "$antes" ]] ||
  morre "livros homônimos se misturaram: $status $corpo"
ok "o mesmo livro não muda nada e o homônimo não se mistura"

[[ -z $(sql "SELECT 'x' FROM auditoria a WHERE a::text LIKE '%Isca-e2e%' UNION ALL SELECT 'x' FROM revisoes r WHERE r.conteudo LIKE '%Isca-e2e%'") ]] ||
  morre "o valor foi gravado"
if docker compose logs --no-color 2> /dev/null | grep -q Isca-e2e; then morre "o valor foi para o registro"; fi
ok "linha com cara de senha não entra em página, auditoria nem registro"

echo "Conversor: completo."
