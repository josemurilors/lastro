import type { Canal, Categoria } from './api'

export const enderecoDo = (c: Canal) => `/canais/${c.id}-${encodeURIComponent(c.nome.toLowerCase().replace(/\s+/g, '-'))}`

export function acharCanal(categorias: Categoria[], id?: number) {
  for (const grupo of categorias) for (const canal of grupo.canais) if (canal.id === id) return { grupo, canal }
}

/** Grupos do AD em que é preciso estar, todos, para ver. */
export const requisitos = (grupoDaCategoria: string | null, doCanal: string | null) =>
  [grupoDaCategoria, doCanal].filter((g): g is string => !!g)

/** Alguma exigência deixa de valer: mais gente passa a ver. */
export const abre = (antes: string[], depois: string[]) => antes.some((g) => !depois.some((d) => d.toLowerCase() === g.toLowerCase()))

export const quemVe = (reqs: string[]) => (reqs.length ? `quem está em ${reqs.join(' e também em ')}` : 'todos que entram')
