import assert from 'node:assert/strict'
import { test } from 'node:test'
import { analisar, gerar, idsDeSecao, serializar, suspeitas, vaoParaOCofre, type Bloco } from '../src/blocos.ts'

test('âncoras distinguem repetições, acentos e sufixos já usados', () => {
  assert.deepEqual(idsDeSecao(['Ação', 'acao-2', 'AÇÃO', 'ação', '!', '?']), ['acao', 'acao-2', 'acao-3', 'acao-4', 'secao', 'secao-2'])
})

const PEDACOS = ['a', 'Nome: ', 'Senha: ', '||', '{{secret:0a1b2c3d}}', '```', '~~~', '\n', '\n', ' ', ':', '#', '- ', '> ', '\t', '\r', 'é', '`', '|', '*']
const sortear = () => Array.from({ length: Math.floor(Math.random() * 40) }, () => PEDACOS[Math.floor(Math.random() * PEDACOS.length)]).join('')

test('Markdown > blocos > Markdown devolve o texto idêntico', () => {
  for (let i = 0; i < 20_000; i++) {
    const s = sortear()
    assert.equal(serializar(analisar(s)), s, JSON.stringify(s))
  }
})

test('reconhece texto, campos, senha e código', () => {
  const md = '## Acesso\n\nIP: 10.0.0.1\nLogin: admin\n\nSenha: {{secret:0a1b2c3d}}\n```sh\nping x\n```\n'
  assert.deepEqual(analisar(md).map((b) => b.tipo), ['texto', 'campos', 'senha', 'codigo'])
})

test('o que o editor gera volta como o mesmo bloco', () => {
  const blocos: Bloco[] = [
    { tipo: 'campos', campos: [{ nome: 'IP', valor: '10.0.0.1' }, { nome: 'Ramal', valor: '201' }], bruto: '' },
    { tipo: 'senha', nome: 'Senha', valor: 'Ab:12=xy', marcador: '', bruto: '' },
    { tipo: 'codigo', linguagem: 'md', codigo: 'um\n```\ndois', bruto: '' },
  ]
  const volta = analisar(serializar(blocos.map((b) => ({ ...b, bruto: gerar(b) }))))
  assert.deepEqual(volta.map((b) => ({ ...b, bruto: '' })), blocos)
})

test('aponta senha escrita às claras, fora de código', () => {
  assert.deepEqual(suspeitas('Senha: abc\n- PIN do cofre: 12\nsenha: ||x||\nSenha: {{secret:0a1b2c3d}}\n```\nsenha: y\n```'), [0, 1])
})

// Mesmos casos de crates/core/src/ocultos.rs: o editor mostra o que o servidor vai guardar.
test('mostra o que vai para o cofre', () => {
  const v = (t: string) => vaoParaOCofre(t)?.map((o) => [o.nome, o.valor])
  assert.deepEqual(v('Login: ana\nSenha: ||Ab:12=xy||\n- **PIN**: || 4321 || e PUK ||99||'), [['Senha', 'Ab:12=xy'], ['PIN', '4321'], ['e PUK', '99']])
  assert.deepEqual(v('a || b || c'), [['a', 'b']])
  for (const t of ['```sh\ntrue || false || echo\n```', 'use a || b no script', '`a || b`', 'vazio ||||']) assert.deepEqual(v(t), [], t)
  for (const t of ['Senha: ||abc', 'abc||', '||duas\nlinhas||', '||a|| e ||b']) assert.equal(vaoParaOCofre(t), null, t)
})

const ID = '0123456789abcdef0123456789abcdef'

test('imagem vira bloco e volta, com a descrição intacta', () => {
  for (const alt of ['', 'tela do roteador', 'a [b] \\c `d` <e>', 'Senha: x', '![outra](anexo:x)']) {
    const md = gerar({ tipo: 'imagem', id: ID, alt, bruto: '' })
    assert.deepEqual(analisar(md), [{ tipo: 'imagem', id: ID, alt, bruto: md }], md)
  }
  const md = `antes\n![foto: rack](anexo:${ID})\n\ndepois`
  assert.deepEqual(analisar(md).map((b) => b.tipo), ['texto', 'imagem', 'texto'])
  assert.equal(serializar(analisar(md)), md)
  assert.deepEqual(suspeitas(`![senha: abc](anexo:${ID})`), [])
  for (const fora of [`ver ![a](anexo:${ID}) aqui`, `![a](https://x/y.png)`, '```\n![a](anexo:' + ID + ')\n```'])
    assert.ok(analisar(fora).every((b) => b.tipo !== 'imagem'), fora)
})

test('envio não terminado não deixa nada no Markdown salvo', () => {
  const pendente: Bloco = { tipo: 'imagem', id: '', alt: 'rack', bruto: '' }
  assert.equal(gerar(pendente), '')
  assert.equal(serializar([{ tipo: 'texto', texto: 'a', bruto: 'a' }, pendente]).trim(), 'a')
})
