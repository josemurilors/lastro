/** Peças que toda tela usa: a coluna de leitura, o cabeçalho, o divisor e o que fica neste navegador. */
import { createContext, type ReactNode, useContext, useState } from 'react'
import { Calado } from './calado'
import { Icone } from './icones'
import { AvisosDaConta } from './primeiro'

export const Janela = createContext({ alternarNav: () => {}, alternarCtx: () => {}, buscar: () => {}, semLogin: false })

/** Só larguras, painel, árvore, tema e ids abertos. Texto digitado nunca passa por aqui. */
export function useGuardado<T>(chave: string, inicial: T) {
  const [valor, setValor] = useState<T>(() => ler(chave, inicial))
  const guardar = (v: T) => {
    setValor(v)
    gravar(chave, v)
  }
  return [valor, guardar] as const
}
export function ler<T>(chave: string, inicial: T): T {
  try {
    return (JSON.parse(localStorage.getItem(`lastro.${chave}`)!) as T) ?? inicial
  } catch {
    return inicial
  }
}
export function gravar(chave: string, valor: unknown) {
  // Navegação privada e cota cheia: a preferência só não fica.
  try {
    localStorage.setItem(`lastro.${chave}`, JSON.stringify(valor))
  } catch {}
}

/** A coluna central. `ramo` pinta a linha do alto quando a tela é da IA. */
export function Tela({ ramo, children }: { ramo?: 'humano' | 'ia'; children: ReactNode }) {
  const { alternarNav, buscar, semLogin } = useContext(Janela)
  return (
    <main className={ramo ? `leitura ramo-${ramo}` : 'leitura'} id="conteudo" tabIndex={-1}>
      <div className="barra">
        <button type="button" className="plano" aria-keyshortcuts="[" onClick={alternarNav}>
          <Icone n="menu" /> Menu
        </button>
        <Calado texto="LASTRO" />
        <button type="button" className="plano" onClick={buscar}>
          <Icone n="buscar" /> Buscar
        </button>
      </div>
      {semLogin && <p className="faixa">Aberto neste computador, sem login.</p>}
      <AvisosDaConta />
      {children}
    </main>
  )
}

/** Separador arrastável, também por setas. `sinal` diz para que lado o valor cresce. */
export function Divisor({ classe, rotulo, valor, min, max, sinal, mudar }: {
  classe: 'divisor-nav' | 'divisor-painel'
  rotulo: string
  valor: number
  min: number
  max: number
  sinal: 1 | -1
  mudar: (v: number) => void
}) {
  const emPe = classe === 'divisor-nav'
  const por = (v: number) => mudar(Math.round(Math.min(Math.max(v, min), max)))
  return (
    <div
      className={`divisor ${classe}`}
      role="separator"
      tabIndex={0}
      aria-orientation={emPe ? 'vertical' : 'horizontal'}
      aria-label={rotulo}
      aria-valuenow={valor}
      aria-valuemin={min}
      aria-valuemax={max}
      onKeyDown={(e) => {
        const mais = emPe ? 'ArrowRight' : 'ArrowDown'
        const menos = emPe ? 'ArrowLeft' : 'ArrowUp'
        if (e.key !== mais && e.key !== menos) return
        e.preventDefault()
        por(valor + (e.key === mais ? 16 : -16) * sinal)
      }}
      onPointerDown={(e) => {
        const alvo = e.currentTarget
        const de = emPe ? e.clientX : e.clientY
        alvo.setPointerCapture(e.pointerId)
        const andar = (m: PointerEvent) => por(valor + ((emPe ? m.clientX : m.clientY) - de) * sinal)
        alvo.addEventListener('pointermove', andar)
        alvo.addEventListener('lostpointercapture', () => alvo.removeEventListener('pointermove', andar), { once: true })
        e.preventDefault()
      }}
    />
  )
}
