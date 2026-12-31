"""Teste o conversor de pasta Markdown em pacote, numa pasta temporária inventada."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "ferramentas/pasta-para-pacote.py"


class Conversor(unittest.TestCase):
    """Rode o script como o usuário rodaria."""

    def setUp(self):
        temporaria = tempfile.TemporaryDirectory()
        self.addCleanup(temporaria.cleanup)
        self.base = Path(temporaria.name)
        self.origem = self.base / "cofre"
        self.destino = self.base / "pacote"
        self.gravar("solta.md", "---\ntags: x\n---\r\nsem quebra no fim")
        self.gravar("Meus Projetos/casa.md", "CONTEUDO-DA-NOTA\n")
        self.gravar("Meus Projetos/casa!.md", "outra\n")
        self.gravar(".oculta/x.md", "não\n")
        self.gravar("fora/y.md", "não\n")
        self.gravar("foto.png", "não\n")
        (self.origem / "atalho.md").symlink_to(self.origem / "solta.md")
        longa = "palavra " * 40
        self.gravar(
            "indice.md",
            "# Índice\n- [[Meus Projetos/casa|Casa]] — reforma da casa\n"
            f"- [[solta]] - {longa}\n- [[sumida]] – nada\n",
        )

    def gravar(self, caminho, texto):
        alvo = self.origem / caminho
        alvo.parent.mkdir(parents=True, exist_ok=True)
        alvo.write_bytes(texto.encode())

    def rodar(self, destino, *extras):
        return subprocess.run(
            [sys.executable, SCRIPT, self.origem, destino, "--nome", "cofre",
             "--grupo", "Meu cofre", *extras],
            capture_output=True, text=True, check=False,
        )

    def test_monta_o_pacote(self):
        antes = {p: p.read_bytes() for p in self.origem.rglob("*.*") if p.is_file()}
        saida = self.rodar(self.destino, "--indice", "indice.md", "--fora", "fora")
        self.assertEqual(saida.returncode, 0, saida.stderr)
        self.assertIn("notas: 3; canais: 2; sem descrição: 1", saida.stdout)
        self.assertIn("atalho.md", saida.stderr)
        self.assertIn("sumida", saida.stderr)
        self.assertNotIn("CONTEUDO-DA-NOTA", saida.stdout + saida.stderr)
        self.assertEqual(antes, {p: p.read_bytes() for p in antes})
        manifesto = json.loads((self.destino / "pacote.json").read_text())
        self.assertEqual(manifesto["formato"], "lastro-pacote/2")
        canais = {c["nome"]: c["pasta"] for c in manifesto["canais"]}
        self.assertEqual(canais["geral"], "geral")
        self.assertRegex(canais["Meus Projetos"], r"^meus-projetos-[0-9a-f]{8}$")

        notas = sorted(self.destino.glob("*/*.md"))
        self.assertEqual(len(notas), 3)
        for nota in notas:
            self.assertRegex(nota.stem, r"^[a-z0-9-]{1,80}$")
            self.assertEqual(nota.stat().st_mode & 0o077, 0)
        self.assertEqual(self.destino.stat().st_mode & 0o077, 0)
        solta = next((self.destino / "geral").iterdir()).read_bytes()
        cabecalho, corpo = solta.split(b"\n---\n", 1)
        self.assertEqual(corpo, (self.origem / "solta.md").read_bytes())
        descricao = cabecalho.decode().split("descricao: ")[1]
        self.assertLessEqual(len(descricao.encode()), 160)
        self.assertTrue(descricao.endswith("palavra"))
        casa = next(n for n in notas if "titulo: Meus Projetos/casa\n" in n.read_text())
        self.assertIn("descricao: reforma da casa\n", casa.read_text())

        outra = self.base / "de-novo"
        self.assertEqual(self.rodar(outra, "--indice", "indice.md", "--fora", "fora").returncode, 0)
        nomes = lambda raiz: sorted(p.relative_to(raiz) for p in raiz.glob("*/*.md"))
        self.assertEqual(nomes(self.destino), nomes(outra))

    def test_recusa_destino_dentro_da_origem_ou_cheio(self):
        for destino in (self.origem, self.origem / "saida"):
            saida = self.rodar(destino)
            self.assertNotEqual(saida.returncode, 0)
            self.assertIn("dentro da origem", saida.stderr)
        self.assertFalse((self.origem / "saida").exists())
        saida = self.rodar(self.origem.parent)
        self.assertIn("vazia", saida.stderr)


if __name__ == "__main__":
    os.umask(0o022)
    unittest.main()
