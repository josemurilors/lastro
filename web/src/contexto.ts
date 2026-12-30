import { createContext } from 'react'
import type { Categoria, Eu } from './api'

export type Contexto = {
  eu: Eu
  cofre: boolean
  /** Há AD: no espaço IA a senha vai para os administradores sem perguntar. */
  ad: boolean
  categorias: Categoria[]
  /** Muda a cada escrita: listas recarregam. */
  versao: number
  atualizar: () => void
}

export const App = createContext<Contexto>(null!)
