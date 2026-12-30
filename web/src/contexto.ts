import { createContext } from 'react'
import type { Categoria, Eu } from './api'

export type Contexto = {
  eu: Eu
  cofre: boolean
  categorias: Categoria[]
  /** Muda a cada escrita: listas recarregam. */
  versao: number
  atualizar: () => void
}

export const App = createContext<Contexto>(null!)
