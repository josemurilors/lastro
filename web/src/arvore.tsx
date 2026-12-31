import { type KeyboardEvent, type MouseEvent, useContext, useEffect, useRef, useState } from 'react'
import type { Alvo } from './admin'
import { api, type Canal, type Categoria, type Espaco, type Item } from './api'
import { emArvore, enderecoDo, nomeDoGrupo, paiDe } from './canais'
import { Dialogo, Link, useDados } from './comum'
import { App } from './contexto'
import { Cadeado, Icone } from './icones'
import { useRota } from './rota'
import { useGuardado } from './tela'

export const ESPACOS: Record<Espaco, string> = { humano: 'Humanos', ia: 'IA' }
const MAXIMO = 50

export const visiveis = (categorias: Categoria[], espaco: Espaco) =>
  emArvore(categorias.filter((g) => g.espaco === espaco && (!g.arquivada_em || g.nivel >= 3)))
    .map((g) => ({ ...g, canais: g.canais.filter((c) => !c.arquivado_em || c.nivel >= 3) }))

let mostrado = ''
/** Traz o item atual para a vista, uma vez por endereço e item: não briga com quem rola a árvore. */
function mostrarAtual(caminho: string) {
  const atual = [...document.querySelectorAll<HTMLElement>('.arvore [aria-current]')].at(-1)
  const onde = `${caminho.split('?')[0]} ${atual?.dataset.k}`
  if (mostrado === onde || !atual?.getClientRects().length) return
  mostrado = onde
  atual.scrollIntoView({ block: 'nearest' })
}

/**
 * Árvore de navegação (`role="tree"`): ramo, grupo, canal e página. Só o que está aberto é
 * desenhado, então "item visível" é todo `treeitem` do DOM.
 */
export function Arvore({ canalAtual }: { canalAtual?: number }) {
  const { categorias, eu } = useContext(App)
  const { caminho } = useRota()
  /** Ramos e grupos começam abertos; canais, fechados. Guarda só o que a pessoa mudou. */
  const [estado, setEstado] = useGuardado<Record<string, boolean>>('arvore', {})
  const aberto = (k: string) => estado[k] ?? !k.startsWith('c')
  const alternar = (k: string, v = !aberto(k)) => setEstado({ ...estado, [k]: v })
  const raiz = useRef<HTMLUListElement>(null)
  const [foco, setFoco] = useState('')
  const espacos: Espaco[] = eu.poderes.includes('espaco_ia') ? ['humano', 'ia'] : ['humano']

  // Um único item no Tab: o focado por último, senão o canal atual, senão o primeiro.
  useEffect(() => {
    const itens = [...raiz.current!.querySelectorAll<HTMLElement>('[role=treeitem]')]
    const alvo = itens.find((e) => e.dataset.k === foco) ?? itens.filter((e) => e.getAttribute('aria-current')).at(-1) ?? itens[0]
    for (const e of itens) e.tabIndex = e === alvo ? 0 : -1
    mostrarAtual(caminho)
  })

  function teclas(e: KeyboardEvent<HTMLUListElement>) {
    if (e.ctrlKey || e.metaKey || e.altKey) return
    const itens = [...raiz.current!.querySelectorAll<HTMLElement>('[role=treeitem]')]
    const atual = e.target as HTMLElement
    const i = itens.indexOf(atual)
    if (i < 0) return
    const k = atual.dataset.k!
    const abre = atual.getAttribute('aria-expanded')
    const ir = (j: number) => itens[Math.min(Math.max(j, 0), itens.length - 1)].focus()
    if (e.key === 'ArrowDown') ir(i + 1)
    else if (e.key === 'ArrowUp') ir(i - 1)
    else if (e.key === 'Home') ir(0)
    else if (e.key === 'End') ir(itens.length - 1)
    else if (e.key === 'ArrowRight') {
      if (abre === 'false') alternar(k, true)
      else if (abre === 'true') ir(i + 1)
    } else if (e.key === 'ArrowLeft') {
      if (abre === 'true') alternar(k, false)
      else atual.parentElement!.parentElement!.closest('li')?.querySelector<HTMLElement>('[role=treeitem]')?.focus()
    } else if ((e.key === 'Enter' || e.key === ' ') && atual.tagName === 'SPAN') alternar(k)
    else if (e.key.length === 1 && /\S/.test(e.key) && !'[]?'.includes(e.key)) {
      const letra = e.key.toLowerCase()
      const depois = [...itens.slice(i + 1), ...itens.slice(0, i)]
      depois.find((x) => x.textContent!.trim().toLowerCase().startsWith(letra))?.focus()
      // A letra é busca na árvore, não atalho.
    } else return
    e.preventDefault()
    e.stopPropagation()
  }

  const seta = (
    <span className="seta">
      <Icone n="seta" />
    </span>
  )
  const nivel = (n: number) => ({ '--nivel': n }) as React.CSSProperties

  /** Um grupo, com os subgrupos antes dos canais. */
  const grupo = (g: Categoria, n: number): React.ReactNode => (
    <li key={g.id} role="none">
      <span role="treeitem" data-k={`g${g.id}`} aria-expanded={aberto(`g${g.id}`)} style={nivel(n)} onClick={() => alternar(`g${g.id}`)}>
        {seta}
        <span className="rotulo">{g.nome}</span>
        {g.grupo_leitura && <Cadeado />}
      </span>
      {aberto(`g${g.id}`) && (
        <ul role="group">
          {visiveis(categorias, g.espaco).filter((s) => s.pai_id === g.id).map((s) => grupo(s, n + 1))}
          {g.canais.map((c) => {
            const k = `c${c.id}`
            const abrir = (e: MouseEvent) => {
              // A seta só abre e fecha; o nome abre o índice e mostra as páginas.
              if ((e.target as Element).closest('.seta')) {
                e.preventDefault()
                alternar(k)
              } else alternar(k, true)
            }
            return (
              <li key={c.id} role="none">
                <Link
                  para={enderecoDo(c)}
                  role="treeitem"
                  data-k={k}
                  aria-expanded={aberto(k)}
                  aria-current={c.id !== canalAtual ? undefined : caminho.startsWith('/canais/') ? 'page' : 'location'}
                  style={nivel(n + 1)}
                  onClick={abrir}
                >
                  {seta}
                  {c.restrito && <Cadeado />}
                  <span className="rotulo">
                    {c.nome}
                    {c.arquivado_em && ' (arquivado)'}
                  </span>
                </Link>
                {aberto(k) && <Paginas canal={c} nivel={n + 3} />}
              </li>
            )
          })}
        </ul>
      )}
    </li>
  )

  return (
    <ul
      className="arvore"
      role="tree"
      aria-label="Espaços, canais e páginas"
      ref={raiz}
      onKeyDown={teclas}
      onFocus={(e) => setFoco((e.target as HTMLElement).dataset.k ?? '')}
    >
      {espacos.map((espaco) => (
        <li key={espaco} role="none" className={`ramo ramo-${espaco}`}>
          <span role="treeitem" data-k={espaco} aria-expanded={aberto(espaco)} style={nivel(0)} onClick={() => alternar(espaco)}>
            {seta}
            <Icone n={espaco} />
            <span className="rotulo">{ESPACOS[espaco]}</span>
          </span>
          {aberto(espaco) && (
            <ul role="group">
              {visiveis(categorias, espaco).filter((g, _, todos) => !paiDe(todos, g)).map((g) => grupo(g, 1))}
              {!visiveis(categorias, espaco).length && <li role="none" className="vazio-ramo">Nenhum grupo ainda.</li>}
            </ul>
          )}
        </li>
      ))}
    </ul>
  )
}

/** As páginas de um canal, buscadas só quando ele abre. */
function Paginas({ canal, nivel }: { canal: Canal; nivel: number }) {
  const { versao } = useContext(App)
  const { caminho } = useRota()
  const { dados } = useDados(() => api<{ itens: Item[] }>('GET', `/documentos?canal=${canal.id}`), `${canal.id} ${versao}`)
  const itens = dados?.itens.filter((d) => !d.arquivado_em)
  // As páginas chegam depois da árvore.
  useEffect(() => mostrarAtual(caminho))
  if (!itens?.length) return null
  return (
    <ul role="group">
      {itens.slice(0, MAXIMO).map((d) => (
        <li key={d.id} role="none">
          <Link
            para={`/documentos/${d.id}`}
            role="treeitem"
            data-k={`d${d.id}`}
            style={{ '--nivel': nivel } as React.CSSProperties}
            aria-current={caminho.split(/[?]/)[0].split('/')[2] === String(d.id) && caminho.startsWith('/documentos/') ? 'page' : undefined}
          >
            <span className="rotulo">{d.titulo}</span>
          </Link>
        </li>
      ))}
      {itens.length > MAXIMO && (
        <li role="none">
          <Link para={enderecoDo(canal)} role="treeitem" data-k={`v${canal.id}`} style={{ '--nivel': nivel } as React.CSSProperties}>
            <span className="rotulo">Ver todas</span>
          </Link>
        </li>
      )}
    </ul>
  )
}

/** Criar e editar grupos e canais. Fora da árvore: botão dentro de `treeitem` não é alcançável. */
export function Organizar({ fechar, administrar }: { fechar: () => void; administrar: (a: Alvo) => void }) {
  const { categorias, eu } = useContext(App)
  const abrir = (a: Alvo) => {
    fechar()
    administrar(a)
  }
  return (
    <Dialogo titulo="Organizar grupos e canais" fechar={fechar}>
      <div className="organizar">
        {(['humano', 'ia'] as const).map((espaco) => {
          const grupos = visiveis(categorias, espaco).filter((g) => g.nivel >= 3)
          const cria = eu.poderes.includes(espaco === 'ia' ? 'espaco_ia' : 'canais')
          if (!grupos.length && !cria) return null
          return (
            <section key={espaco} aria-label={ESPACOS[espaco]}>
              <h3>{ESPACOS[espaco]}</h3>
              <ul>
                {grupos.map((g) => (
                  <li key={g.id}>
                    <span>{nomeDoGrupo(categorias, g)}{g.arquivada_em && ' (arquivado)'}</span>
                    <button type="button" onClick={() => abrir({ novo: 'canal', grupo: g })} aria-label={`Novo canal em ${g.nome}`}>+ canal</button>
                    {!g.pai_id && !g.arquivada_em && (
                      <button type="button" onClick={() => abrir({ novo: 'grupo', pai: g, espaco })} aria-label={`Novo subgrupo em ${g.nome}`}>+ subgrupo</button>
                    )}
                    <button type="button" onClick={() => abrir({ grupo: g })} aria-label={`Editar o grupo ${g.nome}`}>Editar</button>
                    <button type="button" onClick={() => abrir({ grupo: g, apagar: true })} aria-label={`Apagar o grupo ${g.nome}`}>Apagar</button>
                  </li>
                ))}
              </ul>
              {cria && (
                <div className="acoes">
                  <button type="button" onClick={() => abrir({ novo: 'grupo', espaco })}>
                    {espaco === 'ia' ? '+ Novo grupo na IA' : '+ Novo grupo'}
                  </button>
                </div>
              )}
            </section>
          )
        })}
        <div className="acoes">
          <button type="button" onClick={fechar}>Fechar</button>
        </div>
      </div>
    </Dialogo>
  )
}
