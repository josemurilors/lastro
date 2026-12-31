import { useSyncExternalStore } from 'react'

const ouvintes = new Set<() => void>()
let atual = location.pathname + location.search
/** Devolve falso para segurar a navegação (texto não salvo). */
let guarda: (() => boolean) | null = null

function avisar() {
  atual = location.pathname + location.search
  ouvintes.forEach((f) => f())
}

addEventListener('popstate', () => {
  if (location.pathname + location.search === atual) return
  if (guarda && !guarda()) history.pushState(null, '', atual)
  else avisar()
})

/** Leva à seção do endereço, se ela já está na tela. */
export const irASecao = () => document.getElementById(location.hash.slice(1))?.scrollIntoView()

export function ir(para: string, semGuarda = false) {
  if (para === atual) return avisar()
  if (!semGuarda && guarda && !guarda()) return
  history.pushState(null, '', para)
  avisar()
  irASecao()
}

export function guardar(f: (() => boolean) | null) {
  guarda = f
}

const assinar = (f: () => void) => {
  ouvintes.add(f)
  return () => void ouvintes.delete(f)
}

export function useRota() {
  const url = new URL(useSyncExternalStore(assinar, () => atual), location.origin)
  return { partes: url.pathname.split('/').filter(Boolean), busca: url.searchParams, caminho: atual }
}
