import assert from 'node:assert/strict'
import { test } from 'node:test'
import { aceita, criarFila, faltam } from '../src/envios.ts'

const respiro = () => new Promise((r) => setImmediate(r))

/** Fila com o servidor na mão do teste: cada pedido fica aberto até `responder` ou `falhar`. */
function montar() {
  const pedidos: { sinal: AbortSignal; responder: (id: string) => void; falhar: () => void }[] = []
  const prontos: string[] = []
  const fila = criarFila(
    (_, sinal) => new Promise<string>((responder, rejeitar) => {
      sinal.addEventListener('abort', () => rejeitar(new Error('abortado')))
      pedidos.push({ sinal, responder, falhar: () => rejeitar(new Error('caiu')) })
    }),
    (e) => (e as Error).message,
    () => {},
  )
  const enviar = (k: number) => fila.enviar(k, new Blob(['x']), (id) => prontos.push(id))
  return { fila, pedidos, prontos, enviar }
}

test('um envio por vez; o bloco só recebe o id quando termina', async () => {
  const { fila, pedidos, prontos, enviar } = montar()
  enviar(1)
  enviar(2)
  await respiro()
  assert.equal(pedidos.length, 1)
  assert.deepEqual(prontos, [])
  pedidos[0].responder('um')
  await respiro()
  assert.equal(fila.ver(1), undefined)
  assert.equal(pedidos.length, 2)
  assert.deepEqual(prontos, ['um'])
})

test('falha fica para tentar de novo e não trava a fila', async () => {
  const { fila, pedidos, prontos, enviar } = montar()
  enviar(1)
  enviar(2)
  await respiro()
  pedidos[0].falhar()
  await respiro()
  assert.equal(fila.ver(1)!.falha, 'caiu')
  pedidos[1].responder('dois')
  await respiro()
  fila.repetir(1)
  assert.equal(fila.ver(1)!.falha, undefined)
  await respiro()
  pedidos[2].responder('um')
  await respiro()
  assert.deepEqual(prontos, ['dois', 'um'])
})

test('cancelar aborta o pedido, pula o que espera a vez e permite repetir', async () => {
  const { fila, pedidos, prontos, enviar } = montar()
  enviar(1)
  enviar(2)
  enviar(3)
  await respiro()
  fila.cancelar(2)
  fila.cancelar(1)
  await respiro()
  assert.ok(pedidos[0].sinal.aborted)
  assert.equal(fila.ver(1)!.falha, 'Envio cancelado.')
  assert.equal(pedidos.length, 2, 'o cancelado na espera não é enviado')
  fila.limpar()
  await respiro()
  assert.ok(pedidos[1].sinal.aborted)
  assert.deepEqual(prontos, [])
})

test('recusa o que não é PNG, JPEG ou WebP e conta o que falta', () => {
  assert.deepEqual(['image/png', 'image/jpeg', 'image/webp', '', 'image/svg+xml', 'image/gif', 'image/heic', 'application/pdf'].map((type) => aceita({ type })), [true, true, true, true, false, false, false, false])
  assert.equal(faltam(0, 0), '')
  assert.equal(faltam(2, 0), 'Publicar espera: 2 imagens sendo enviadas.')
  assert.equal(faltam(1, 1), 'Publicar espera: 1 imagem sendo enviada e 1 imagem não enviada (tente de novo ou remova).')
})
