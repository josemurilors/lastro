#!/usr/bin/env bash
# Aceite de docs/pacote.md em instalações descartáveis (outro projeto, outras portas, segredos
# próprios). Requisitos: imagem construída (docker compose build) e Python com PyYAML.
set -euo pipefail
cd "$(dirname "$0")/.."
raiz=$PWD
base=$(mktemp -d)
export COMPOSE_PROJECT_NAME=lastro-pacote COMPOSE_FILE=docker-compose.yml:portas.yml COMPOSE_PROFILES=cofre
URL=https://lastro.localhost:18445
SENHA=$(openssl rand -hex 16)
export SENHA
CADASTRADA=Cofre-Marcador-$RANDOM$RANDOM-x9
OCULTA=Oculta-Marcador-$RANDOM$RANDOM-x9
CLARA=Clara-Marcador-$RANDOM$RANDOM-x9
CHAVE=ghp_$(openssl rand -hex 18)
inst=
: > "$base/saidas.log"

derrubar() {
  [[ -z $inst ]] || (cd "$inst" && docker compose down -v --remove-orphans > /dev/null 2>&1) || true
}
trap 'derrubar; rm -rf "$base"' EXIT
ok() { echo "ok   $1"; }
morre() {
  echo "FALHOU: $1" >&2
  tail -20 "$base/saidas.log" >&2
  exit 1
}

instalar() { # instalação vazia, com cofre
  derrubar
  inst=$(mktemp -d -p "$base")
  cp -r docker-compose.yml Caddyfile infra "$inst/"
  printf 'services:\n  caddy:\n    ports: !override ["127.0.0.1:18082:80", "127.0.0.1:18445:443"]\n' > "$inst/portas.yml"
  cd "$inst"
  infra/preparar.sh > /dev/null
  printf '%s\n%s\n' "$SENHA" "$SENHA" | infra/conta-local.sh plantao > /dev/null 2>&1
  docker compose up -d --no-build > /dev/null 2>> "$base/saidas.log" || morre "compose não subiu"
  for _ in $(seq 60); do
    curl -ksf "$URL/healthz" > /dev/null && break
    sleep 1
  done
  infra/iniciar-cofre.sh > /dev/null
  jar=$inst/jar csrf=
  pedir POST /sessao/local "{\"login\":\"plantao\",\"senha\":\"$SENHA\"}"
  csrf=$(campo csrf)
  pedir POST /sessao/confirmar "{\"senha\":\"$SENHA\"}"
}
pedir() { # método rota [corpo]; a resposta fica em $corpo
  corpo=$(printf '%s' "${3-}" | curl -ksS --fail-with-body -b "$jar" -c "$jar" -X "$1" ${csrf:+-H "x-csrf: $csrf"} \
    ${3+-H 'content-type: application/json' --data-binary @-} "$URL/api$2") || morre "$1 $2: $corpo"
}
campo() { python3 -c 'import json,sys; v=json.load(sys.stdin)
for k in sys.argv[1].split("."): v=v[int(k)] if isinstance(v,list) else v[k]
print(v)' "$1" <<< "$corpo"; }
sql() { docker compose exec -T postgres psql -U postgres -d lastro -Atc "$1"; }
estado() { sql "SELECT (SELECT count(*) FROM categorias), (SELECT count(*) FROM canais), (SELECT count(*) FROM documentos), (SELECT count(*) FROM revisoes), (SELECT count(*) FROM origens)"; }

# Roda o comando, guarda a saída em $saida e no log; `falha` exige erro, `certo` exige sucesso.
certo() {
  saida=$(infra/pacote.sh "$@" 2>&1) || morre "pacote $*: $saida"
  printf '%s\n' "$saida" >> "$base/saidas.log"
}
falha() { # trecho argumentos...
  local trecho=$1
  shift
  if saida=$(infra/pacote.sh "$@" 2>&1); then morre "pacote $* deveria falhar: $saida"; fi
  printf '%s\n' "$saida" >> "$base/saidas.log"
  [[ $saida == *"$trecho"* ]] || morre "pacote $*: falhou sem dizer '$trecho': $saida"
}
novo_pacote() { # pasta conteúdo-do-arquivo
  mkdir -p "$1/usar-ia"
  printf '{"formato":"lastro-pacote/1","nome":"ruim","grupo":"Ruim","canais":[{"pasta":"usar-ia","nome":"usar-ia"}],"criado_em":"2026-01-01"}\n' > "$1/pacote.json"
  printf '%s' "$2" > "$1/usar-ia/a.md"
}

instalar
pedir POST /categorias '{"nome":"Guia da equipe","grupo_leitura":null}'
grupo=$(campo id)
pedir POST /canais "{\"categoria_id\":$grupo,\"nome\":\"usar-ia\",\"grupo_leitura\":null}"
canal=$(campo id)
pedir POST /canais "{\"categoria_id\":$grupo,\"nome\":\"só redes\",\"grupo_leitura\":\"redes\"}"
restrito=$(campo id)
pedir POST /documentos "{\"tipo\":\"doc\",\"canal_id\":$canal,\"titulo\":\"Como pedir: a uma IA\",\"conteudo\":\"Veja [[Como conferir]].\\n\\n---\\nfim sem quebra\"}"
pedir POST /documentos "{\"tipo\":\"runbook\",\"canal_id\":$canal,\"titulo\":\"Como conferir\",\"conteudo\":\"Senha: ||$CADASTRADA||\\n\",\"grupo_segredo\":\"ti\"}"
pedir POST /documentos "{\"tipo\":\"doc\",\"canal_id\":$restrito,\"titulo\":\"Mapa da rede\",\"conteudo\":\"só redes\\n\"}"

certo exportar "Guia da equipe" "$base/a"
[[ $saida == *"só redes"* ]] || morre "não listou o canal restrito: $saida"
grep -rq 'Mapa da rede' "$base/a" && morre "canal restrito saiu sem a opção"
grep -rq "$CADASTRADA" "$base/a" && morre "senha saiu no pacote"
grep -rq '{{secret:' "$base/a" && morre "referência de segredo saiu no pacote"
grep -rq 'senha no cofre: ' "$base/a" || morre "sem o aviso de senha no cofre"
certo exportar "Guia da equipe" "$base/b" --com-restritos
grep -rq 'Mapa da rede' "$base/b" || morre "--com-restritos não levou o canal"
ok "6: canal restrito só sai com --com-restritos, e senha não sai"
falha "vazia" exportar "Guia da equipe" "$base/a"

antes=$(estado)
certo importar "$base/a" --aplicar
[[ $(estado) == "$antes" ]] || morre "reimportar na origem mudou algo: $antes -> $(estado)"
ok "reimportar o exportado na própria instalação não duplica"

instalar
certo importar "$base/a"
[[ $(sql 'SELECT count(*) FROM documentos') == 0 && $saida == *"novas: 2"* ]] || morre "só mostrar gravou, ou contou errado: $saida"
falha "--quem-ve" importar "$base/a" --aplicar
[[ $(sql 'SELECT count(*) FROM documentos') == 0 ]] || morre "gravou sem dizer quem vê"
certo importar "$base/a" --aplicar --quem-ve todos
certo exportar "Guia da equipe" "$base/c"
diff -r "$base/a" "$base/c" || morre "exportar de novo deu arquivos diferentes"
ok "1: exportar, importar em instalação vazia e exportar dá arquivos idênticos"
[[ $(sql "SELECT string_agg(DISTINCT u.tipo, ',') FROM revisoes r JOIN usuarios u ON u.id = r.autor_id") == local ]] || morre "autor não é a conta local"
[[ $(sql "SELECT bool_or(liberado_ia) FROM documentos") == f ]] || morre "liberado_ia"

antes=$(estado)
auditoria=$(sql "SELECT count(*) FROM auditoria WHERE acao <> 'pacote.exportado'")
certo importar "$base/a" --aplicar
[[ $(estado) == "$antes" && $(sql "SELECT count(*) FROM auditoria WHERE acao <> 'pacote.exportado'") == "$auditoria" ]] || morre "a segunda importação mudou algo"
ok "2: importar duas vezes não muda nada na segunda"

um=$(grep -rl 'Como pedir' "$base/a"/usar-ia/*.md | head -1)
outro=$(grep -rl '^titulo: Como conferir$' "$base/a"/usar-ia/*.md)
id=$(sql "SELECT id FROM documentos WHERE titulo LIKE 'Como pedir%'")
pedir POST "/documentos/$id/revisoes" '{"base_numero":1,"titulo":"Como pedir: a uma IA","conteudo":"editado na tela\n"}'
cp -r "$base/a" "$base/d"
echo "mudou no pacote" >> "$base/d/usar-ia/$(basename "$um")"
echo "também mudou" >> "$base/d/usar-ia/$(basename "$outro")"
certo importar "$base/d" --aplicar
[[ $saida == *"em conflito: 1"* && $saida == *"atualizadas: 1"* && $saida == *"$(basename "$um")"* ]] || morre "relatório do conflito: $saida"
[[ $(sql "SELECT conteudo FROM revisoes WHERE documento_id = $id ORDER BY numero DESC LIMIT 1") == "editado na tela" ]] || morre "edição feita no Lastro foi sobrescrita"
ok "3: edição feita no Lastro não é sobrescrita; a que só mudou no pacote entra"

pedir POST /segredos "{\"rotulo\":\"teste\",\"tipo\":\"senha\",\"grupo_leitura\":\"ti\",\"valor\":\"$CADASTRADA\"}"
antes=$(estado)
cabecalho=$'---\ntitulo: Ruim\n---\n'
i=0
for corpo_ruim in "linha um"$'\n'"use $CADASTRADA aqui" "linha um"$'\n'"x ||$OCULTA||" "linha um"$'\n'"Senha: $CLARA" "linha um"$'\n'"{{secret:0a1b2c3d}}" "linha um"$'\n'"use $CHAVE aqui"; do
  i=$((i + 1))
  novo_pacote "$base/senha$i" "$cabecalho$corpo_ruim"
  printf '%sboa\n' "$cabecalho" > "$base/senha$i/usar-ia/b.md"
  falha "usar-ia/a.md, linha 5" importar "$base/senha$i" --aplicar --quem-ve todos
  for v in "$CADASTRADA" "$OCULTA" "$CLARA" "$CHAVE"; do
    [[ $saida != *"$v"* ]] || morre "o valor apareceu na saída"
  done
done
[[ $(estado) == "$antes" ]] || morre "pacote barrado gravou algo: $antes -> $(estado)"
registros=$(docker compose logs --no-color; sql "SELECT coalesce(string_agg(detalhes::text, ' '), '') FROM auditoria")
for v in "$CADASTRADA" "$OCULTA" "$CLARA" "$CHAVE"; do
  [[ $registros != *"$v"* ]] || morre "o valor foi para o log ou a auditoria"
done
ok "4: senha cadastrada, ||valor||, 'Senha: abc', referência e chave conhecida barram tudo, sem o valor"

novo_pacote "$base/link" "$cabecalho"
ln -s /etc/hostname "$base/link/usar-ia/c.md"
falha "link simbólico" importar "$base/link" --aplicar --quem-ve todos
novo_pacote "$base/ponto" "$cabecalho"
sed -i 's|"pasta":"usar-ia"|"pasta":"../usar-ia"|' "$base/ponto/pacote.json"
falha "pasta" importar "$base/ponto" --aplicar --quem-ve todos
novo_pacote "$base/grande" "$cabecalho"
head -c 270000 /dev/zero | tr '\0' a >> "$base/grande/usar-ia/a.md"
falha "256 KB" importar "$base/grande" --aplicar --quem-ve todos
novo_pacote "$base/json" "$cabecalho"
echo '{' > "$base/json/pacote.json"
falha "pacote.json" importar "$base/json" --aplicar --quem-ve todos
[[ $(estado) == "$antes" ]] || morre "pacote recusado gravou algo"
ok "5: '..', link simbólico, arquivo grande e JSON inválido são recusados sem gravar"
printf '%sboa\n' $'---\ntitulo: Nota da IA\ndescricao: o que ha\n---\n' > "$base/senha3/usar-ia/b.md"
sed -i 's|"nome":"ruim"|"nome":"da-ia"|' "$base/senha3/pacote.json"
falha "quem vê" importar "$base/senha3" --aplicar --espaco ia --quem-ve todos
certo importar "$base/senha3" --aplicar --espaco ia --pular-barradas
[[ $saida == *"barrada: usar-ia/a.md, linha 5"* && $saida != *"$CLARA"* ]] || morre "relatório das barradas: $saida"
[[ $(sql "SELECT g.espaco, d.descricao FROM documentos d JOIN canais c ON c.id = d.canal_id JOIN categorias g ON g.id = c.categoria_id WHERE d.titulo = 'Nota da IA'") == "ia|o que ha" ]] || morre "nota no espaço IA"
printf '%sSenha: %s\n' "$cabecalho" "$CLARA" > "$base/senha3/usar-ia/b.md"
certo importar "$base/senha3" --aplicar --espaco ia --pular-barradas
[[ $saida != *"não está mais no pacote"* ]] || morre "barrada listada como sumida: $saida"
falha "outro espaço" importar "$base/senha3" --aplicar --pular-barradas --quem-ve todos
ok "7: espaço IA, descrição e --pular-barradas"
mkdir -p "$base/cofre/Meus Projetos"
printf 'solta\n' > "$base/cofre/solta.md"
printf 'casa\n' > "$base/cofre/Meus Projetos/casa.md"
printf -- '- [[casa]] — reforma\n' > "$base/cofre/indice.md"
python3 "$raiz/ferramentas/pasta-para-pacote.py" "$base/cofre" "$base/convertido" --nome cofre --grupo "Cofre" --indice indice.md >> "$base/saidas.log" 2>&1 || morre "conversão da pasta"
certo importar "$base/convertido" --aplicar --espaco ia
[[ $(sql "SELECT descricao FROM documentos WHERE titulo = 'Meus Projetos/casa'") == reforma ]] || morre "descrição da pasta convertida"
certo importar "$base/convertido" --aplicar --espaco ia
[[ $saida == *"novas: 0; atualizadas: 0; iguais: 2"* ]] || morre "reimportar a pasta convertida: $saida"
ok "8: pasta convertida entra no espaço IA e reimportar não muda nada"
[[ $(sql 'SELECT verificar_auditoria() IS NULL, (SELECT count(*) FROM verificar_revisoes())') == 't|0' ]] || morre "cadeia"
cd "$raiz"
# Exportação geral em duas instalações vazias. Os títulos exercitam colisões de caminho.
instalar
pedir POST /categorias '{"nome":"Grupo / teste","grupo_leitura":null}'
grupo=$(campo id)
pedir POST /categorias "{\"nome\":\"..\",\"pai_id\":$grupo,\"grupo_leitura\":null}"
sub=$(campo id)
pedir POST /canais "{\"categoria_id\":$sub,\"nome\":\"só redes\",\"grupo_leitura\":\"redes\"}"
restrito=$(campo id)
pedir POST /categorias '{"nome":"Grupo IA","espaco":"ia","grupo_leitura":null}'
grupo_ia=$(campo id)
pedir POST /canais "{\"categoria_id\":$grupo_ia,\"nome\":\"Canal IA\",\"grupo_leitura\":null}"
canal_ia=$(campo id)
for titulo in 'Á / B' 'a / b' 'Á / B' '..' '# Sim: não'; do
  pedir POST /documentos "{\"tipo\":\"doc\",\"canal_id\":$restrito,\"titulo\":\"$titulo\",\"conteudo\":\"Veja [[true]].\\nSenha: ||$CADASTRADA||\",\"grupo_segredo\":\"redes\"}"
done
python3 - "$base/amostra.png" <<'PYIMG'
import struct
import sys
import zlib

def bloco(tipo, dados):
    return struct.pack(">I", len(dados)) + tipo + dados + struct.pack(">I", zlib.crc32(tipo + dados))

with open(sys.argv[1], "wb") as png:
    png.write(b"\x89PNG\r\n\x1a\n")
    png.write(bloco(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)))
    png.write(bloco(b"IDAT", zlib.compress(b"\0\xaa\xbb\xcc")))
    png.write(bloco(b"IEND", b""))
PYIMG
corpo=$(curl -ksSf -b "$jar" -H "x-csrf: $csrf" -H 'Content-Type: image/png' \
  --data-binary "@$base/amostra.png" "$URL/api/anexos")
anexo=$(campo id)
pedir POST /documentos "{\"tipo\":\"doc\",\"canal_id\":$canal_ia,\"titulo\":\"true\",\"conteudo\":\"![Amostra](anexo:$anexo)\"}"
pedir POST /documentos "{\"tipo\":\"doc\",\"canal_id\":$canal_ia,\"titulo\":\"Título não publicado\",\"conteudo\":\"Palavra-chave: contrato\"}"
pulada=$(campo id)
sql "UPDATE canais SET nome = 'Senha: nome privado' WHERE id = $canal_ia"
certo exportar-tudo "$base/tudo"
[[ $saida == *"Páginas puladas: 1"* ]] || morre "faltou a contagem"
grep -q "nome substituído" "$base/tudo/avisos.txt" || morre "faltou o aviso de nome"
grep -rq "Senha: nome privado" "$base/tudo" && morre "nome sensível saiu"
grep -q "página $pulada pulada" "$base/tudo/avisos.txt" || morre "faltou o aviso"
[[ -s $base/tudo/restritos.txt ]] || morre "faltou a lista dos restritos"
grep -rFq "$CADASTRADA" "$base/tudo" && morre "senha na exportação geral"
curl -ksSf -b "$jar" "$URL/api/exportar" -o "$base/tudo.zip"
certo exportar-tudo "$base/versoes" --guardar 1
certo exportar-tudo "$base/versoes" --guardar 1
[[ $(find "$base/versoes" -mindepth 1 -maxdepth 1 -type d | wc -l) == 1 ]] ||
  morre "não reteve uma versão"

instalar
certo importar-tudo "$base/tudo" --aplicar --quem-ve todos
certo exportar-tudo "$base/volta"
python3 - "$base" <<'PYTEST'
from collections import Counter
from pathlib import Path
import sys
import zipfile
import yaml

base = Path(sys.argv[1])

def notas(arquivos):
    saida = Counter()
    for caminho, dados in arquivos:
        assert ".." not in Path(caminho).parts and not Path(caminho).is_absolute()
        nota = dados.decode()
        assert nota.startswith("---\n")
        cabecalho, texto = nota[4:].split("\n---\n", 1)
        metadados = yaml.safe_load(cabecalho)
        assert set(metadados) - {"links_lastro"} == {"titulo", "tipo", "descricao", "espaco", "estado",
            "autor", "criado_em", "alterado_por", "alterado_em", "revisao", "aliases"}
        assert metadados["aliases"] == [metadados["titulo"]]
        if metadados["espaco"] == "humanos":
            assert "|true]]" in texto
        bruto = texto.encode()
        for inicio, prefixo in reversed(metadados.get("links_lastro", [])):
            prefixo = prefixo.encode()
            assert bruto[inicio:inicio + len(prefixo)] == prefixo
            bruto = bruto[:inicio] + bruto[inicio + len(prefixo):]
        texto = bruto.decode()
        assert isinstance(metadados["titulo"], str)
        assert isinstance(metadados["criado_em"], str)
        if metadados["espaco"] == "ia":
            assert metadados["estado"] == "nao_revisado"
        saida[metadados["espaco"], metadados["titulo"], texto] += 1
    return saida

def pasta(nome):
    raiz = base / nome
    return notas((str(p.relative_to(raiz)), p.read_bytes()) for p in raiz.rglob("*.md"))

origem = pasta("tudo")
assert sum(origem.values()) == 6
assert origem == pasta("volta")
imagens = {p.name: p.read_bytes() for p in (base / "tudo").rglob("_imagens/*")}
assert len(imagens) == 1
assert imagens == {p.name: p.read_bytes() for p in (base / "volta").rglob("_imagens/*")}
with zipfile.ZipFile(base / "tudo.zip") as zipado:
    assert zipado.testzip() is None
    nomes = zipado.namelist()
    assert len(nomes) == len(set(n.lower() for n in nomes))
    assert notas((n, zipado.read(n)) for n in nomes if n.endswith(".md")) == origem
    assert "restritos.txt" not in nomes
    assert imagens == {Path(n).name: zipado.read(n) for n in nomes if "/_imagens/" in n}
PYTEST
ok "exportação geral: nomes, YAML, ZIP, retenção, senhas e ida e volta"

echo "Aceite do pacote: completo."
