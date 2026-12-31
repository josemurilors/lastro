"""Exponha a memória do Lastro via MCP stdio."""

import ipaddress
import json
import os
import re
import signal
import ssl
import stat
import sys
from http.client import HTTPException
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, HTTPSHandler, ProxyHandler, Request, build_opener

MODERNA = "2026-07-28"
ANTERIORES = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
META = "io.modelcontextprotocol/"
INFO = {"name": "lastro", "version": "1.0.0"}
CAPACIDADES = {"tools": {}}
INSTRUCOES = ("Memória do usuário: projetos, decisões, preferências e soluções. Consulte `lembrar` antes de "
              "procurar em arquivos ou dizer que não sabe.")
TETO = 128 * 1024
PRAZO = 15
TEXTO = {"type": "string", "pattern": r"\S"}
PERGUNTA = {**TEXTO, "maxLength": 2000}
FERRAMENTAS = [
    {
        "name": nome, "description": descricao,
        "annotations": {"readOnlyHint": True},
        "inputSchema": {"type": "object", "additionalProperties": False,
                        "properties": campos, "required": obrigatorios},
    }
    for nome, descricao, campos, obrigatorios in [
        ("mapa", "Veja o que existe na memória, com filtro opcional por canal.",
         {"canal": TEXTO}, []),
        ("lembrar", "Antes de responder de memória sobre projetos, decisões ou preferências, "
         "busque com palavras específicas e até três formulações.",
         {"perguntas": {"type": "array", "items": PERGUNTA, "minItems": 1, "maxItems": 3},
          "limite_bytes": {"type": "integer", "minimum": 0, "maximum": 12000}}, ["perguntas"]),
        ("abrir", "Abra pela referência quando o trecho recuperado não bastar.",
         {"ref": PERGUNTA}, ["ref"]),
    ]
]
ESQUEMAS = {item["name"]: item["inputSchema"] for item in FERRAMENTAS}


class ErroLastro(Exception):
    """Carregue uma mensagem segura para o cliente."""


class SemRedirecionamento(HTTPRedirectHandler):
    """Impeça o reenvio da credencial por redirecionamento."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        """Recuse o redirecionamento."""
        return None


def _token():
    try:
        with open(os.environ.get("LASTRO_TOKEN_ARQUIVO", ""), "rb",
                  opener=lambda nome, flags: os.open(nome, flags | os.O_NONBLOCK)) as arquivo:
            modo = os.fstat(arquivo.fileno()).st_mode
            if not stat.S_ISREG(modo) or modo & 0o077:
                raise ErroLastro("Use um arquivo comum com permissão 600 em LASTRO_TOKEN_ARQUIVO.")
            dados = arquivo.read(4097)
    except (OSError, ValueError):
        raise ErroLastro("Configure LASTRO_TOKEN_ARQUIVO com um arquivo de token legível.") from None
    if len(dados) > 4096 or not re.fullmatch(rb"lastro_[A-Za-z0-9_-]+", dados.strip()):
        raise ErroLastro("O arquivo precisa conter um token de IA válido do Lastro.")
    return dados.strip().decode("ascii")


def _origem():
    try:
        raw = os.environ.get("LASTRO_URL", "https://lastro.localhost")
        url = urlsplit(raw)
        porta = url.port
        if (url.scheme not in ("http", "https") or not url.hostname or url.username is not None
                or url.path not in ("", "/") or url.query or url.fragment
                or re.search(r"[\s\\?#]", raw)):
            raise ValueError
    except ValueError:
        raise ErroLastro("Configure LASTRO_URL com uma origem HTTP ou HTTPS válida.") from None
    if url.scheme == "http":
        if url.hostname == "localhost":
            return "http://127.0.0.1" + (f":{porta}" if porta is not None else "")
        try:
            local = ipaddress.ip_address(url.hostname).is_loopback
        except ValueError:
            local = False
        if not local:
            raise ErroLastro("HTTP sem TLS só é permitido em loopback. Use HTTPS em LASTRO_URL.")
    return url._replace(path="").geturl()


def _erro_http(erro):
    codigo = erro.code
    if 300 <= codigo < 400:
        return "Redirecionamento recusado. Configure LASTRO_URL com o endereço final."
    if codigo == 429:
        espera = erro.headers.get("Retry-After", "")
        prazo = f" {espera} s" if re.fullmatch(r"[0-9]{1,9}", espera) else ""
        return f"Limite de pedidos atingido. Aguarde{prazo} antes de tentar novamente."
    if 500 <= codigo < 600:
        return f"O Lastro falhou (HTTP {codigo}). Tente novamente mais tarde."
    return {
        401: "Token recusado, revogado ou vencido. Gere outro token de IA no Lastro.",
        403: "Sem permissão. Confira os acessos da IA em Configurações.",
        404: "Referência ou rota não encontrada. Confira a referência e a versão do Lastro.",
    }.get(codigo, f"O Lastro recusou o pedido (HTTP {codigo}). Confira os argumentos.")


def _expirou(_sinal=None, _quadro=None):
    raise ErroLastro("O Lastro não respondeu em 15 s. Tente novamente.")


def _consultar(nome, argumentos):
    url = _origem() + "/api/memoria/" + nome
    token = _token()
    contexto = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    try:
        contexto.load_default_certs()
        if ca := os.environ.get("LASTRO_CA"):
            contexto.load_verify_locations(cafile=ca)
    except (OSError, ValueError):
        raise ErroLastro("Configure LASTRO_CA com o arquivo PEM da CA do Caddy.") from None
    cliente = build_opener(ProxyHandler({}), SemRedirecionamento(), HTTPSHandler(context=contexto))
    corpo = None
    headers = {"Authorization": "Bearer " + token, "Accept": "application/json"}
    if nome == "lembrar":
        corpo = json.dumps(argumentos).encode("utf-8")
        headers["Content-Type"] = "application/json"
    elif argumentos:
        url += "?" + urlencode(argumentos)
    signal.setitimer(signal.ITIMER_REAL, PRAZO)
    try:
        with cliente.open(Request(url, data=corpo, headers=headers), timeout=PRAZO) as resposta:
            dados = resposta.read(TETO + 1)
    except HTTPError as erro:
        with erro:
            raise ErroLastro(_erro_http(erro)) from None
    except (OSError, HTTPException, ValueError) as erro:
        causa = erro.reason if isinstance(erro, URLError) else erro
        if isinstance(causa, ssl.SSLCertVerificationError):
            raise ErroLastro("Certificado não confiável. Confira LASTRO_URL e aponte "
                             "LASTRO_CA para o PEM da CA do Caddy.") from None
        if isinstance(causa, TimeoutError):
            _expirou()
        raise ErroLastro("Lastro fora do ar ou inacessível. Confira LASTRO_URL e o serviço.") from None
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
    if len(dados) > TETO:
        raise ErroLastro("Resposta do Lastro acima de 128 KiB.")
    try:
        dados = json.loads(dados.decode("utf-8"))
        if not isinstance(dados, dict) or not all(
            isinstance(dados.get(campo), str) for campo in ("texto", "aviso")
        ):
            raise ValueError
    except (ValueError, RecursionError):
        raise ErroLastro("O Lastro retornou uma resposta inválida.") from None
    return (dados["texto"] + "\n\n" + dados["aviso"]).replace(token, "[token ocultado]")


def _valido(valor, esquema):
    tipo = esquema["type"]
    if tipo == "string":
        return (isinstance(valor, str) and bool(valor.strip())
                and ("maxLength" not in esquema or len(valor.encode("utf-8")) <= esquema["maxLength"]))
    if tipo == "integer":
        return type(valor) is int and esquema["minimum"] <= valor <= esquema["maximum"]
    return (isinstance(valor, list) and esquema["minItems"] <= len(valor) <= esquema["maxItems"]
            and all(_valido(item, esquema["items"]) for item in valor))


def _chamar(nome, argumentos):
    esquema = ESQUEMAS[nome]
    campos = esquema["properties"]
    try:
        if (not isinstance(argumentos, dict) or argumentos.keys() - campos.keys()
                or set(esquema["required"]) - argumentos.keys()
                or not all(_valido(valor, campos[chave]) for chave, valor in argumentos.items())):
            raise ErroLastro("Argumentos inválidos. Confira o esquema da ferramenta.")
        texto = _consultar(nome, argumentos)
        erro = False
    except ErroLastro as falha:
        texto, erro = str(falha), True
    except UnicodeEncodeError:
        texto, erro = "Argumentos inválidos. Use texto UTF-8.", True
    return {"content": [{"type": "text", "text": texto}], "isError": erro}


def _erro(codigo, mensagem, **extras):
    return {"error": {"code": codigo, "message": mensagem, **extras}}


def _pedido(mensagem, inicializado):
    metodo = mensagem["method"]
    parametros = mensagem.get("params", {})
    if not isinstance(parametros, dict):
        return _erro(-32602, "Parâmetros inválidos.")
    if metodo == "initialize":
        pedida = parametros.get("protocolVersion")
        if not isinstance(pedida, str):
            return _erro(-32602, "Informe protocolVersion.")
        versao = pedida if pedida in ANTERIORES else ANTERIORES[0]
        return {"result": {"protocolVersion": versao, "capabilities": CAPACIDADES,
                           "serverInfo": INFO, "instructions": INSTRUCOES}}

    meta = parametros.get("_meta", {})
    if not isinstance(meta, dict):
        return _erro(-32602, "Metadados inválidos.")
    moderna = metodo == "server/discover" or META + "protocolVersion" in meta
    if moderna:
        pedida = meta.get(META + "protocolVersion")
        if not isinstance(pedida, str):
            return _erro(-32602, "Informe a versão do protocolo em _meta.")
        if pedida != MODERNA:
            dados = {"supported": [MODERNA]}
            if re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", pedida):
                dados["requested"] = pedida
            return _erro(-32022, "Versão do protocolo não suportada.", data=dados)

    if metodo == "server/discover":
        resultado = {"supportedVersions": [MODERNA], "capabilities": CAPACIDADES,
                     "instructions": INSTRUCOES}
    elif metodo == "ping":
        resultado = {}
    elif metodo not in ("tools/list", "tools/call"):
        return _erro(-32601, "Método desconhecido.")
    elif not moderna and not inicializado:
        return _erro(-32600, "Inicialize a conexão MCP primeiro.")
    elif metodo == "tools/list":
        resultado = {"tools": FERRAMENTAS}
    else:
        nome = parametros.get("name")
        if not isinstance(nome, str) or nome not in ESQUEMAS:
            return _erro(-32602, "Ferramenta desconhecida.")
        resultado = _chamar(nome, parametros.get("arguments", {}))
    if moderna:
        resultado.update(resultType="complete", _meta={META + "serverInfo": INFO})
    return {"result": resultado}


def _constante_invalida(_valor):
    raise ValueError


def _processar(linha, inicializado):
    try:
        mensagem = json.loads(linha.decode("utf-8"), parse_constant=_constante_invalida)
    except (ValueError, RecursionError):
        return None, _erro(-32700, "JSON inválido."), inicializado
    if (not isinstance(mensagem, dict) or mensagem.get("jsonrpc") != "2.0"
            or not isinstance(mensagem.get("method"), str)):
        return None, _erro(-32600, "Requisição inválida."), inicializado
    if "id" not in mensagem:
        return None, None, inicializado
    identificador = mensagem["id"]
    if type(identificador) not in (str, int):
        return None, _erro(-32600, "ID inválido."), inicializado
    resposta = _pedido(mensagem, inicializado)
    inicializado = inicializado or (mensagem["method"] == "initialize" and "result" in resposta)
    return identificador, resposta, inicializado


def main():
    """Processe pedidos em ordem e encerre ao fechar stdin."""
    if len(sys.argv) != 1:
        print("Configure o Lastro pelas variáveis de ambiente.", file=sys.stderr)
        return 2
    signal.signal(signal.SIGALRM, _expirou)
    inicializado = False
    for linha in sys.stdin.buffer:
        identificador, resposta, inicializado = _processar(linha, inicializado)
        if resposta is not None:
            print(json.dumps({"jsonrpc": "2.0", "id": identificador, **resposta}), flush=True)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except BrokenPipeError:
        with open(os.devnull, "w") as destino:
            os.dup2(destino.fileno(), sys.stdout.fileno())
