import type { Canal, Categoria } from './api'

export const enderecoDo = (c: Canal) => `/canais/${c.id}-${encodeURIComponent(c.nome.toLowerCase().replace(/\s+/g, '-'))}`

export function acharCanal(categorias: Categoria[], id?: number) {
  for (const grupo of categorias) for (const canal of grupo.canais) if (canal.id === id) return { grupo, canal }
}

export const paiDe = (categorias: Categoria[], g: Categoria) => categorias.find((p) => p.id === g.pai_id)

/** "Pai › Subgrupo", ou só o nome. */
export const nomeDoGrupo = (categorias: Categoria[], g: Categoria) => [paiDe(categorias, g)?.nome, g.nome].filter(Boolean).join(' › ')

/** Cada grupo seguido dos seus subgrupos. Sem o de cima à vista, o subgrupo fica na raiz. */
export const emArvore = (grupos: Categoria[]) =>
  grupos.filter((g) => !paiDe(grupos, g)).flatMap((g) => [g, ...grupos.filter((s) => s.pai_id === g.id)])

/** Grupos do AD em que é preciso estar, todos, para ver. */
export const requisitos = (grupoDaCategoria: string | null, doCanal: string | null) =>
  [grupoDaCategoria, doCanal].filter((g): g is string => !!g)


// Cada requisito é uma lista de equipes e pessoas, ou o aviso de que só os gerentes entram.
export const quemVe = (reqs: string[]) =>
  reqs.length ? `restrito a ${reqs.map((r) => (r === 'só quem gerencia' ? 'quem gerencia' : r)).join(' e também a ')}` : 'todos que entram'
