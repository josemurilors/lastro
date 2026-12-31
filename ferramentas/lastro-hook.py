"""Consulte o Lastro a cada pergunta do Claude Code (evento UserPromptSubmit)."""

import importlib.util
import json
import os
from pathlib import Path
import re
import signal
import sys

PRAZO = 2
TETO_PERGUNTA = 2000
TETO_CONTEXTO = 1200
CABECALHO = "Notas do Lastro que podem ter relação com a pergunta; abra com a ferramenta `abrir` se precisar."
# Bloco sem fechamento vai até o fim: na dúvida, não sai da máquina.
BLOCOS = re.compile(r"<(system-reminder|pasted_content)\b[^<>]*>.*?(?:</\1\b[^<>]*>|\Z)", re.DOTALL)


def _transporte():
    sys.dont_write_bytecode = True
    spec = importlib.util.spec_from_file_location("lastro_mcp", Path(__file__).resolve().with_name("lastro-mcp.py"))
    modulo = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(modulo)
    return modulo


def _contexto():
    pergunta = BLOCOS.sub(" ", json.load(sys.stdin.buffer)["prompt"]).strip()
    if pergunta.startswith(("/", "!")) or len(pergunta.split()) < 2:
        return None
    pergunta = pergunta.encode("utf-8")[:TETO_PERGUNTA].decode("utf-8", "ignore")
    mcp = _transporte()
    signal.signal(signal.SIGALRM, mcp._expirou)
    dados, _, token = mcp._pedir("lembrar", {"perguntas": [pergunta], "indice": True}, prazo=PRAZO)
    # Sem `indice: true` a API é antiga e devolveu trechos, não o índice.
    if dados.get("indice") is not True or not dados["texto"]:
        return None
    # Um título com `</system-reminder>` sairia do bloco em que o Claude Code põe o contexto.
    notas = dados["texto"].replace("<", "‹")
    contexto = "\n".join((CABECALHO, notas, dados["aviso"])).replace(token, "[token ocultado]")
    # Descartar em vez de cortar: um endereço pela metade abriria outra nota.
    return contexto if len(contexto.encode("utf-8")) <= TETO_CONTEXTO else None


def main():
    """Escreva o achado em stdout; em qualquer falha, saia com 0 e sem saída."""
    try:
        if contexto := _contexto():
            print(json.dumps({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit",
                                                     "additionalContext": contexto}}), flush=True)
    except Exception as falha:
        # Só o tipo: a mensagem da exceção pode citar a pergunta.
        if os.environ.get("LASTRO_HOOK_DEBUG") == "1":
            print("lastro-hook: " + type(falha).__name__, file=sys.stderr)


if __name__ == "__main__":
    main()
