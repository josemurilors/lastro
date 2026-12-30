import assert from 'node:assert/strict'
import { test } from 'node:test'
import { analisar, gerar, serializar, suspeitas, tituloDe, vaoParaOCofre, type Bloco, depoisDoEnvio } from '../src/blocos.ts'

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

test('título sai da primeira linha sem levar senha', () => {
  assert.deepEqual(tituloDe('Troca de cabo\nrack 3'), { titulo: 'Troca de cabo', conteudo: 'rack 3' })
  assert.deepEqual(tituloDe('Senha: ||abc||'), { titulo: 'Senha', conteudo: 'Senha: ||abc||' })
  assert.deepEqual(tituloDe('||abc||'), { titulo: 'Informação', conteudo: '||abc||' })
})

// Mesmos casos de crates/core/src/ocultos.rs: a caixa mostra o que o servidor vai guardar.
test('mostra o que vai para o cofre', () => {
  const v = (t: string) => vaoParaOCofre(t)?.map((o) => [o.nome, o.valor])
  assert.deepEqual(v('Login: ana\nSenha: ||Ab:12=xy||\n- **PIN**: || 4321 || e PUK ||99||'), [['Senha', 'Ab:12=xy'], ['PIN', '4321'], ['e PUK', '99']])
  assert.deepEqual(v('a || b || c'), [['a', 'b']])
  for (const t of ['```sh\ntrue || false || echo\n```', 'use a || b no script', '`a || b`', 'vazio ||||']) assert.deepEqual(v(t), [], t)
  for (const t of ['Senha: ||abc', 'abc||', '||duas\nlinhas||', '||a|| e ||b']) assert.equal(vaoParaOCofre(t), null, t)
})

test('depois do envio sai só o que foi enviado', () => {
  assert.equal(depoisDoEnvio('abc', 'abc'), '')
  assert.equal(depoisDoEnvio('abc\nmais', 'abc'), 'mais')
  assert.equal(depoisDoEnvio('antes abc', 'abc'), 'antes abc') // mexeu no começo: nada some
  assert.equal(depoisDoEnvio('outra coisa', 'abc'), 'outra coisa')
  assert.equal(depoisDoEnvio('', 'abc'), '')
  for (let i = 0; i < 2000; i++) {
    const enviado = sortear()
    const digitado = sortear().replace(/^\n+/, '')
    assert.equal(depoisDoEnvio(enviado + digitado, enviado), digitado)
  }
})
