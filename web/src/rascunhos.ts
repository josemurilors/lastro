/** Texto ainda não salvo. Só em memória: pode conter senha, então nunca vai para o armazenamento do navegador. */
import { type ErroApi } from './api'
import { type Bloco, serializar } from './blocos'

export type BlocoEd = Bloco & { k: number }
export type Rascunho = { titulo: string; blocos: BlocoEd[]; resumo: string; base: number; original: string; grupo: number | string; cauda: string }

/** Editores abertos ou deixados para depois, por `doc:id` ou `novo:canal`. */
export const rascunhos = new Map<string, Rascunho>()
/** Texto da caixa de cada canal. */
export const caixas = new Map<number, string>()
/** Envios em andamento e a falha do último, por canal (caixa) ou chave de rascunho (editor): valem
    mesmo que a pessoa troque de canal. */
export const emEnvio = new Set<number | string>()
export const falhas = new Map<number | string, ErroApi>()
const ouvintes = new Set<() => void>()
export const assinarCaixas = (f: () => void) => (ouvintes.add(f), () => void ouvintes.delete(f))
export const avisarCaixas = () => ouvintes.forEach((f) => f())
/** O que está aberto em blocos em cada canal: a informação nova ou o id em edição. */
export const emEdicao = new Map<number, 'novo' | number>()

export const assinatura = (titulo: string, blocos: Bloco[], resumo: string) => JSON.stringify([titulo, serializar(blocos), resumo])
export const sujo = (r: Rascunho) => assinatura(r.titulo, r.blocos, r.resumo) !== r.original
export const pendente = () => [...caixas.values()].some(Boolean) || [...rascunhos.values()].some(sujo)
export function limpar() {
  rascunhos.clear()
  caixas.clear()
  emEdicao.clear()
  falhas.clear()
}

addEventListener('beforeunload', (e) => {
  if (pendente()) e.preventDefault()
})
