import { type ReactNode, useState } from 'react'
import { createPortal } from 'react-dom'
import { api, ErroApi } from './api'
import { Dialogo, Envio, Falha } from './comum'
import { Confirmar } from './segredo'

export const NIVEIS = ['', 'Ver', 'Escrever', 'Gerenciar']

export const PODERES: Record<string, string> = {
  pessoas: 'Criar e desativar contas, criar equipes',
  canais: 'Criar grupos de canais',
  espaco_ia: 'Ver e organizar o espaço IA',
  auditoria: 'Ver os Registros',
  agentes: 'Cuidar das identidades de IA',
}

type Efeito = { usuario: number; pessoa: string; tipo: 'canal' | 'grupo' | 'poder' | 'segredo'; alvo: string; nome: string; nivel: number }
type Alcance = { tipo: 'canal' | 'grupo' | 'segredo' | 'papel'; nome: string; nivel: number }
type Previa = { previa: string; ganha: Efeito[]; perde: Efeito[]; ocultos: boolean; ia_retirados?: number; alcanca?: Alcance[] }

const alcanca = (a: Alcance) =>
  a.tipo === 'papel' ? `o que pode quem é ${a.nome}`
    : a.tipo === 'segredo' ? `revelar a senha ${a.nome}`
      : `${NIVEIS[a.nivel]} em ${a.tipo === 'grupo' ? 'grupo ' : ''}${a.nome}`

const frase = (e: Efeito) =>
  e.tipo === 'poder' ? (PODERES[e.alvo] ?? e.alvo).toLowerCase()
    : e.tipo === 'segredo' ? `revelar a senha ${e.nome}`
      : `${NIVEIS[e.nivel]} em ${e.tipo === 'grupo' ? 'grupo ' : ''}${e.nome}`

function PorPessoa({ titulo, itens }: { titulo: string; itens: Efeito[] }) {
  if (!itens.length) return null
  const pessoas = new Map<number, Efeito[]>()
  for (const i of itens) pessoas.set(i.usuario, [...(pessoas.get(i.usuario) ?? []), i])
  return (
    <>
      <h3>{titulo}</h3>
      <ul>
        {[...pessoas].map(([id, de]) => (
          <li key={id}><strong>{de[0].pessoa}</strong>: {de.map(frase).join(', ')}</li>
        ))}
      </ul>
    </>
  )
}

/**
 * Grava uma mudança de permissão: pede a senha quando o servidor exige (428) e mostra quem ganha e
 * quem perde antes de valer (409 com prévia). Ponha `dialogos` dentro do formulário ou diálogo.
 */
export function useGravar(nota?: string, para = 'mudar quem acessa') {
  const [ocupado, setOcupado] = useState(false)
  const [erro, setErro] = useState<unknown>()
  const [passo, setPasso] = useState<ReactNode>()

  async function gravar<T = void>(metodo: string, rota: string, corpo: object, feito: (r: T) => void) {
    setOcupado(true)
    setErro(undefined)
    setPasso(undefined)
    try {
      const r = await api<T>(metodo, rota, corpo)
      setOcupado(false)
      feito(r)
    } catch (e) {
      setOcupado(false)
      const previa = e instanceof ErroApi && e.status === 409 ? (e.corpo.previa as Previa | undefined) : undefined
      const fechar = () => setPasso(undefined)
      if (e instanceof ErroApi && e.status === 428)
        setPasso(<Confirmar para={para} fechar={fechar} feito={() => void gravar(metodo, rota, corpo, feito)} />)
      else if (previa)
        setPasso(
          <Dialogo titulo="Quem ganha e quem perde" fechar={fechar}>
            <PorPessoa titulo="Ganham" itens={previa.ganha} />
            <PorPessoa titulo="Perdem" itens={previa.perde} />
            {previa.alcanca && (
              <>
                <h3>Quem entrar pelo grupo da rede passa a ter</h3>
                {previa.alcanca.length ? <ul>{previa.alcanca.map((a) => <li key={a.tipo + a.nome}>{alcanca(a)}</li>)}</ul> : <p>Nada por enquanto.</p>}
              </>
            )}
            {!!previa.ia_retirados && <p>A liberação para as IAs cai nos canais que perderem leitores.</p>}
            {nota && <p>{nota}</p>}
            {previa.ocultos && <p>Há efeitos em lugares que você não vê.</p>}
            <div className="acoes">
              <button type="button" className="principal" autoFocus onClick={() => void gravar(metodo, rota, { ...corpo, previa: previa.previa }, feito)}>
                Confirmar e salvar
              </button>
              <button type="button" onClick={fechar}>Voltar</button>
            </div>
          </Dialogo>,
        )
      else setErro(e)
    }
  }

  // Fora do formulário de quem grava: diálogo com formulário não pode ficar dentro de outro, e o
  // envio dele não sobe até o de fora.
  const dialogos = (
    <>
      {!!erro && <Falha erro={erro} />}
      {passo && createPortal(<div onSubmit={(e) => e.stopPropagation()}>{passo}</div>, document.body)}
    </>
  )
  return { gravar, ocupado, dialogos }
}

/** Rodapé padrão de formulário que grava. */
export function Salvar({ ocupado, fechar, children = 'Salvar' }: { ocupado: boolean; fechar: () => void; children?: ReactNode }) {
  return (
    <div className="acoes">
      <Envio className="principal" ocupado={ocupado} fazendo="Salvando…">{children}</Envio>
      <button type="button" onClick={fechar}>Cancelar</button>
    </div>
  )
}

/** Lista de marcar com filtro: pessoas ou equipes. */
export function Marcar({ titulo, opcoes, marcados, mudar }: {
  titulo: string
  opcoes: { id: number; nome: string; detalhe?: string }[]
  marcados: number[]
  mudar: (ids: number[]) => void
}) {
  const [q, setQ] = useState('')
  const vistas = opcoes.filter((o) => `${o.nome} ${o.detalhe ?? ''}`.toLowerCase().includes(q.toLowerCase()))
  return (
    <fieldset>
      <legend>{titulo}</legend>
      {opcoes.length > 8 && <input type="search" aria-label={`Filtrar ${titulo.toLowerCase()}`} placeholder="Filtrar" value={q} onChange={(e) => setQ(e.target.value)} />}
      {!opcoes.length && <p className="discreto">Ninguém para escolher.</p>}
      <div className="marcas">
        {vistas.map((o) => (
          <label key={o.id} className="marcar">
            <input type="checkbox" checked={marcados.includes(o.id)} onChange={(e) => mudar(e.target.checked ? [...marcados, o.id] : marcados.filter((m) => m !== o.id))} />
            {o.nome}
            {o.detalhe && <span className="discreto"> {o.detalhe}</span>}
          </label>
        ))}
      </div>
    </fieldset>
  )
}
