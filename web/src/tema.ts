import { gravar, ler } from './tela'

export type Tema = 'sistema' | 'claro' | 'escuro'
export const NOMES_DE_TEMA: Record<Tema, string> = { sistema: 'do sistema', claro: 'claro', escuro: 'escuro' }

const escuro = matchMedia('(prefers-color-scheme: dark)')
export const temaEscolhido = () => ler<Tema>('tema', 'sistema')

function aplicar() {
  const t = temaEscolhido()
  document.documentElement.dataset.tema = t === 'sistema' ? (escuro.matches ? 'escuro' : 'claro') : t
}

export function escolherTema(t: Tema) {
  gravar('tema', t)
  aplicar()
}

escuro.addEventListener('change', aplicar)
aplicar()
