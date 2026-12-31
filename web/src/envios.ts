/** Fila de envio de imagens. Sem dependência de tela nem de rede, para o `node --test` alcançar. */
export type Envio = { arquivo: Blob; corte: AbortController; pronto: (id: string) => void; falha?: string }

/** Recusa na hora o que se sabe não servir; quem decide pelo conteúdo é o servidor. */
export const aceita = (a: { type: string }) => !a.type || /^image\/(png|jpeg|webp)$/.test(a.type)
export const RECUSA = 'Só imagens PNG, JPEG ou WebP. SVG, GIF, HEIC e outros formatos: salve ou exporte como PNG ou JPEG.'

/** Frase da barra de envio; vazia quando nada falta. */
export function faltam(indo: number, falhas: number) {
  const partes = []
  if (indo) partes.push(indo === 1 ? '1 imagem sendo enviada' : `${indo} imagens sendo enviadas`)
  if (falhas) partes.push(falhas === 1 ? '1 imagem não enviada (tente de novo ou remova)' : `${falhas} imagens não enviadas (tente de novo ou remova)`)
  return partes.length ? `Publicar espera: ${partes.join(' e ')}.` : ''
}

/**
 * Um envio por vez: a API só trata duas imagens ao mesmo tempo na instalação toda.
 * A chave é a do bloco. `pronto` não é chamado para envio cancelado.
 */
export function criarFila(
  mandar: (arquivo: Blob, sinal: AbortSignal) => Promise<string>,
  explicar: (erro: unknown) => string,
  mudou: () => void,
) {
  const envios = new Map<number, Envio>()
  let vez = Promise.resolve()

  function enviar(k: number, arquivo: Blob, pronto: (id: string) => void) {
    const e: Envio = { arquivo, corte: new AbortController(), pronto }
    envios.set(k, e)
    mudou()
    vez = vez.then(async () => {
      if (e.corte.signal.aborted) return
      try {
        const id = await mandar(arquivo, e.corte.signal)
        if (e.corte.signal.aborted) return
        envios.delete(k)
        pronto(id)
      } catch (x) {
        if (e.corte.signal.aborted) return
        e.falha = explicar(x)
      }
      mudou()
    })
  }
  function cancelar(k: number) {
    const e = envios.get(k)
    if (!e) return
    e.corte.abort()
    e.falha = 'Envio cancelado.'
    mudou()
  }
  return {
    enviar,
    cancelar,
    ver: (k: number) => envios.get(k),
    repetir(k: number) {
      const e = envios.get(k)
      if (e?.falha) enviar(k, e.arquivo, e.pronto)
    },
    limpar() {
      envios.forEach((e) => e.corte.abort())
      envios.clear()
    },
  }
}
