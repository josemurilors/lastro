import assert from 'node:assert/strict'
import { test } from 'node:test'
import { type Capitulo, type Edicoes, montar } from '../src/importacao.ts'

const capitulos: Capitulo[] = [0, 1, 2, 3].map((origem) => ({
  origem, titulo: `Capítulo ${origem}`, descricao: `Sobre ${origem}`, bytes: 10, comeco: 'texto que não pode voltar',
  secoes: [{ secao: 1, titulo: 'Um' }, { secao: 2, titulo: 'Dois' }], avisos: [], retiradas: [],
}))
const itens = (e: Edicoes) => montar(capitulos, e)

test('sem edição vão todos, só com a origem', () => {
  assert.deepEqual(itens({}), [{ origem: 0 }, { origem: 1 }, { origem: 2 }, { origem: 3 }])
})

test('renomear e descrever só mandam o que mudou; nome vazio mantém o do livro', () => {
  assert.deepEqual(itens({ 0: { titulo: ' Portas ', descricao: '' }, 1: { titulo: 'Capítulo 1', descricao: 'Sobre 1' }, 2: { titulo: '  ' } }),
    [{ origem: 0, titulo: 'Portas', descricao: '' }, { origem: 1 }, { origem: 2 }, { origem: 3 }])
})

test('juntar vale com um marcado antes e não leva nome próprio', () => {
  assert.deepEqual(itens({ 0: { juntar: true }, 1: { juntar: true, titulo: 'Perdido' } }).slice(0, 2),
    [{ origem: 0 }, { origem: 1, juntar: true }])
  assert.deepEqual(itens({ 0: { fora: true }, 1: { juntar: true, titulo: 'Fica' } })[0], { origem: 1, titulo: 'Fica' })
})

test('dividir sai em ordem de seção, com nome só se digitado', () => {
  assert.deepEqual(itens({ 2: { dividir: { 2: 'Segundo', 1: '' } }, 3: { dividir: {} } }).slice(2),
    [{ origem: 2, dividir: [{ secao: 1 }, { secao: 2, titulo: 'Segundo' }] }, { origem: 3 }])
})

test('combinações: desmarcar, juntar, dividir e renomear, sem texto do livro', () => {
  const r = itens({ 1: { fora: true, titulo: 'x', dividir: { 1: '' } }, 2: { juntar: true, dividir: { 2: '' } }, 3: { titulo: 'Fim' } })
  assert.deepEqual(r, [{ origem: 0 }, { origem: 2, juntar: true, dividir: [{ secao: 2 }] }, { origem: 3, titulo: 'Fim' }])
  assert.ok(!JSON.stringify(r).includes('texto'))
  assert.deepEqual(itens({ 0: { fora: true }, 1: { fora: true }, 2: { fora: true }, 3: { fora: true } }), [])
})
