#!/usr/bin/env python3
"""Monta um pacote do Lastro (docs/pacote.md) a partir de uma pasta Markdown. Só lê a origem.

As mensagens mostram caminhos, nunca o conteúdo de uma nota.
"""

import argparse
from datetime import date
from fnmatch import fnmatchcase
import hashlib
import json
import os
from pathlib import Path
import re
import sys

# Os limites de crates/api/src/pacote.rs, documentos.rs e canais.rs, em bytes.
TAMANHO, ARQUIVOS, TITULO, NOME, DESCRICAO = 256 * 1024, 1000, 300, 100, 160
ACENTOS = str.maketrans("áàâãäéêèëíîìïóôõòöúûùüçñ", "aaaaaeeeeiiiiooooouuuucn")
ITEM = re.compile(r"^\s*-\s*\[\[([^\]|]+)(?:\|[^\]]*)?\]\]\s*[-–—]\s*(.*\S)")


def avisar(mensagem):
    print(f"aviso: {mensagem}", file=sys.stderr)


def slug(texto):
    """O mesmo nome que `formato::slug` produz."""
    limpo = re.sub(r"[^a-z0-9]+", "-", texto.lower().translate(ACENTOS)).lstrip("-")
    return limpo[:60].rstrip("-") or "sem-titulo"


def resumo8(texto):
    return hashlib.sha256(texto.encode()).hexdigest()[:8]


def cortar(texto, limite):
    """Corta em fim de palavra, sem passar de `limite` bytes."""
    if len(texto.encode()) <= limite:
        return texto
    comeco = texto.encode()[:limite].decode(errors="ignore")
    if texto[len(comeco)] != " " and " " in comeco:
        comeco = comeco.rsplit(" ", 1)[0]
    return comeco.rstrip()


def achar_notas(origem, fora):
    """Caminhos relativos dos .md, sem ocultos, links simbólicos e o que `--fora` tirar."""
    notas = []
    for raiz, pastas, arquivos in os.walk(origem):
        base = Path(raiz).relative_to(origem)
        ficam = []
        for nome in sorted(pastas + arquivos):
            rel = (base / nome).as_posix()
            if nome.startswith(".") or any(fnmatchcase(rel, g) for g in fora):
                continue
            if os.path.islink(os.path.join(raiz, nome)):
                avisar(f"link simbólico ignorado: {rel!r}")
            elif nome in pastas:
                ficam.append(nome)
            elif nome.endswith(".md") and os.path.isfile(os.path.join(raiz, nome)):
                notas.append(rel)
        pastas[:] = ficam
    return sorted(notas)


def descricoes(indice, notas):
    """Descrição de cada nota citada no índice, por caminho ou pelo nome sem a pasta."""
    por_caminho = {n[:-3].lower(): n for n in notas}
    por_nome = {}
    for nota in notas:
        por_nome.setdefault(nota[:-3].rsplit("/", 1)[-1].lower(), []).append(nota)
    achadas = {}
    for linha in indice.splitlines():
        item = ITEM.match(linha)
        if not item:
            continue
        alvo = item[1].split("#")[0].strip().rstrip("\\").removesuffix(".md")
        nota = por_caminho.get(alvo.lower())
        if nota is None and len(por_nome.get(alvo.lower(), [])) == 1:
            nota = por_nome[alvo.lower()][0]
        if nota is None:
            avisar(f"alvo do índice sem nota (ou ambíguo): {alvo!r}")
        else:
            achadas.setdefault(nota, cortar(" ".join(item[2].split()), DESCRICAO))
    return achadas


def montar(origem, destino, nome, grupo, indice=None, fora=()):
    origem, destino = Path(origem).resolve(), Path(destino).resolve()
    if not origem.is_dir():
        raise ValueError("a origem não é uma pasta")
    if destino == origem or origem in destino.parents:
        raise ValueError("o destino não pode ficar dentro da origem")
    if destino.exists() and (not destino.is_dir() or any(destino.iterdir())):
        raise ValueError("o destino precisa ser uma pasta vazia")
    if not re.fullmatch(r"[a-z0-9-]{1,80}", nome):
        raise ValueError("--nome só com minúsculas, números e hífen (até 80)")
    if not grupo.strip() or len(grupo.encode()) > NOME:
        raise ValueError(f"--grupo vazio ou com mais de {NOME} bytes")

    notas = achar_notas(origem, fora)
    texto_do_indice = None
    if indice:
        caminho = origem / indice
        if caminho.is_symlink() or origem not in caminho.resolve().parents:
            raise ValueError("--indice precisa ser um arquivo da origem, sem link")
        texto_do_indice = caminho.read_text(encoding="utf-8-sig")
        notas = [n for n in notas if origem / n != caminho]
    descritas = descricoes(texto_do_indice, notas) if texto_do_indice else {}

    canais, arquivos, sem_descricao = {}, [], 0
    for rel in notas:
        titulo = rel[:-3]
        # Nome que não é UTF-8 ou tem quebra de linha não cabe no cabeçalho.
        if not titulo.isprintable() or len(titulo.encode()) > TITULO:
            avisar(f"fica de fora, nome inválido ou longo demais: {rel!r}")
            continue
        corpo = (origem / rel).read_bytes()
        descricao = descritas.get(rel)
        linha = f"descricao: {descricao}\n" if descricao else ""
        nota = f"---\ntitulo: {titulo}\ntipo: doc\n{linha}---\n".encode() + corpo
        try:
            corpo.decode()
        except UnicodeDecodeError:
            avisar(f"fica de fora, não é UTF-8: {rel!r}")
            continue
        if len(nota) > TAMANHO or b"\0" in corpo:
            avisar(f"fica de fora, passa de 256 KB ou tem byte nulo: {rel!r}")
            continue
        primeiro = rel.split("/")[0] if "/" in rel else "geral"
        canal = cortar(primeiro.strip(), NOME) or "geral"
        chave = canal.lower()
        if chave not in canais:
            # O sufixo só depende do nome: pasta nova não muda o caminho das antigas.
            pasta = slug(chave)
            if pasta != chave:
                pasta = f"{pasta}-{resumo8(chave)}"
            canais[chave] = {"pasta": pasta, "nome": canal}
        sem_descricao += not descricao
        arquivos.append((f"{canais[chave]['pasta']}/{slug(titulo)}-{resumo8(rel)}.md", nota))

    if not arquivos:
        raise ValueError("nenhuma nota para levar")
    if len(arquivos) > ARQUIVOS:
        raise ValueError(f"{len(arquivos)} notas, o limite é {ARQUIVOS}: use --fora")

    anterior = os.umask(0o077)
    try:
        destino.mkdir(parents=True, exist_ok=True)
        destino.chmod(0o700)
        for canal in canais.values():
            (destino / canal["pasta"]).mkdir()
        for caminho, nota in arquivos:
            (destino / caminho).write_bytes(nota)
        manifesto = {
            "formato": "lastro-pacote/2",
            "nome": nome,
            "grupo": grupo,
            "canais": [canais[c] for c in sorted(canais)],
            "criado_em": date.today().isoformat(),
        }
        (destino / "pacote.json").write_text(
            json.dumps(manifesto, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    finally:
        os.umask(anterior)
    print(f"notas: {len(arquivos)}; canais: {len(canais)}; sem descrição: {sem_descricao}")


def main(argumentos=None):
    p = argparse.ArgumentParser(description="Monta um pacote do Lastro de uma pasta Markdown.")
    p.add_argument("pasta")
    p.add_argument("destino", help="pasta vazia, fora da origem")
    p.add_argument("--nome", required=True, help="identidade do pacote (minúsculas e hífen)")
    p.add_argument("--grupo", required=True, help="nome do grupo no Lastro")
    p.add_argument("--indice", help="arquivo com as linhas '- [[nota]] — descrição'")
    p.add_argument("--fora", action="append", default=[], help="glob de caminho a deixar de fora")
    a = p.parse_args(argumentos)
    try:
        montar(a.pasta, a.destino, a.nome, a.grupo, a.indice, a.fora)
    except UnicodeError:
        sys.exit("erro: o índice não é UTF-8")
    except (ValueError, OSError) as erro:
        sys.exit(f"erro: {erro}")


if __name__ == "__main__":
    main()
