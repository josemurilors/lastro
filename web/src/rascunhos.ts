/** Texto ainda não salvo. Só em memória: pode conter senha, então nunca vai para o armazenamento do navegador. */
import { type ErroApi } from './api'
import { type Bloco, serializar } from './blocos'

export type BlocoEd = Bloco & { k: number }
export type Rascunho = { tipo: string; titulo: string; blocos: BlocoEd[]; resumo: string; base: number; original: string; grupo: number | string; cauda: string }

/** Editores abertos ou deixados para depois, por `doc:id` ou `novo:canal`. */
export const rascunhos = new Map<string, Rascunho>()
/** Envios em andamento e a falha do último, por chave de rascunho: valem mesmo que a pessoa troque de tela. */
export const emEnvio = new Set<string>()
export const falhas = new Map<string, ErroApi>()
const ouvintes = new Set<() => void>()
export const assinarEnvios = (f: () => void) => (ouvintes.add(f), () => void ouvintes.delete(f))
export const avisarEnvios = () => ouvintes.forEach((f) => f())

export const assinatura = (titulo: string, blocos: Bloco[], resumo: string) => JSON.stringify([titulo, serializar(blocos), resumo])
export const sujo = (r: Rascunho) => assinatura(r.titulo, r.blocos, r.resumo) !== r.original
export const pendente = () => [...rascunhos.values()].some(sujo)
export function limpar() {
  rascunhos.clear()
  falhas.clear()
}

addEventListener('beforeunload', (e) => {
  if (pendente()) e.preventDefault()
})
