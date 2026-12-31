import { useContext, useEffect, useRef, useState } from 'react'
import { api, type Item } from './api'
import { ESPACOS } from './arvore'
import { idsDeSecao } from './blocos'
import { acharCanal, enderecoDo, nomeDoGrupo } from './canais'
import { Lentos } from './comum'
import { App } from './contexto'
import { Icone, type NomeDeIcone } from './icones'
import { ir } from './rota'

export type Acao = { nome: string; icone: NomeDeIcone; fazer: () => void }
type Achado = { chave: string; icone: NomeDeIcone; nome: string; caminho: string; trecho?: string; para?: string; fazer?: () => void }

/** Endereço da página, já na seção achada. */
const enderecoDaPagina = ({ id, secao }: Item) =>
  `/documentos/${id}${secao ? `#${idsDeSecao(Array(secao.iguais_antes + 1).fill(secao.titulo)).at(-1)}` : ''}`

/** O servidor alterna texto comum e termo achado, separados por U+0001 e U+0002. */
const Trecho = ({ texto }: { texto: string }) => (
  <small className="trecho">{texto.split(/[\u0001\u0002]/).map((t, i) => (i % 2 ? <mark key={i}>{t}</mark> : t))}</small>
)

/** `Ctrl+K`: canais, páginas e ações. `Enter` abre; `Ctrl+Enter`, em outra aba. */
export function Busca({ acoes, fechar }: { acoes: Acao[]; fechar: () => void }) {
  const { categorias, versao } = useContext(App)
  const [q, setQ] = useState('')
  const [sel, setSel] = useState(0)
  const [paginas, setPaginas] = useState<{ termo: string; itens: Item[]; erro?: boolean }>({ termo: '', itens: [] })
  const ref = useRef<HTMLDialogElement>(null)
  const termo = q.trim()

  const navegou = useRef(false)
  useEffect(() => {
    const origem = document.activeElement as HTMLElement | null
    ref.current!.showModal()
    // Quem abriu outra tela segue nela; o foco na árvore engoliria os atalhos de letra.
    return () => void (navegou.current ? requestAnimationFrame(() => document.getElementById('conteudo')?.focus({ preventScroll: true })) : origem?.focus())
  }, [])
  useEffect(() => {
    if (!termo) return
    let vivo = true
    const t = setTimeout(() => {
      api<{ itens: Item[] }>('GET', `/documentos?q=${encodeURIComponent(termo)}`).then(
        (r) => vivo && setPaginas({ termo, itens: r.itens }),
        () => vivo && setPaginas({ termo, itens: [], erro: true }),
      )
    }, 40)
    return () => {
      vivo = false
      clearTimeout(t)
    }
  }, [termo, versao])

  const casa = (s: string) => s.toLowerCase().includes(termo.toLowerCase())
  /** Nome igual, que começa, que contém; por último, o que só casou no texto ou no grupo. */
  const posto = (s: string) => {
    const [n, t] = [s.toLowerCase(), termo.toLowerCase()]
    return n === t ? 0 : n.startsWith(t) ? 1 : n.includes(t) ? 2 : 3
  }
  const lugar = (id: number) => {
    const a = acharCanal(categorias, id)
    return a ? `${ESPACOS[a.grupo.espaco]} › ${nomeDoGrupo(categorias, a.grupo)} › ${a.canal.nome}` : ''
  }
  const canais: Achado[] = categorias
    .flatMap((g) => g.canais.filter((c) => !c.arquivado_em).map((c) => ({ g, c })))
    .filter(({ g, c }) => casa(`${c.nome} ${nomeDoGrupo(categorias, g)}`))
    .sort((a, b) => posto(a.c.nome) - posto(b.c.nome))
    .slice(0, 6)
    .map(({ g, c }) => ({ chave: `c${c.id}`, icone: 'canal', nome: c.nome, caminho: `Canal · ${ESPACOS[g.espaco]} › ${nomeDoGrupo(categorias, g)}`, para: enderecoDo(c) }))
  const buscando = !!termo && paginas.termo !== termo
  const doTexto: Achado[] = !termo || buscando
    ? []
    : paginas.itens.slice(0, 20).map((d) => ({
        chave: `d${d.id}`,
        icone: 'pagina',
        nome: `${d.titulo}${d.arquivado_em ? ' (arquivada)' : ''}`,
        caminho: [lugar(d.canal_id), d.secao?.titulo].filter(Boolean).join(' › '),
        trecho: d.trecho,
        para: enderecoDaPagina(d),
      }))
  const daqui: Achado[] = acoes.filter((a) => casa(a.nome)).map((a) => ({ chave: a.nome, icone: a.icone, nome: a.nome, caminho: 'Ação', fazer: a.fazer }))
  const achados = termo ? [...[...canais, ...doTexto].sort((a, b) => posto(a.nome) - posto(b.nome)), ...daqui] : [...daqui, ...canais]
  const escolhido = Math.min(sel, Math.max(achados.length - 1, 0))

  function abrir(a: Achado | undefined, outraAba = false) {
    if (!a) return
    if (outraAba && a.para) return void window.open(a.para, '_blank', 'noopener')
    navegou.current = !!a.para
    fechar()
    if (a.para) ir(a.para)
    else a.fazer!()
  }

  return (
    <dialog ref={ref} className="busca" aria-label="Buscar" onClose={fechar} onClick={(e) => e.target === e.currentTarget && fechar()}>
      <input
        role="combobox"
        aria-label="Buscar páginas, canais e ações"
        aria-expanded="true"
        aria-controls="achados"
        aria-activedescendant={achados.length ? `achado-${escolhido}` : undefined}
        aria-autocomplete="list"
        autoComplete="off"
        autoFocus
        placeholder="Buscar páginas, canais e ações"
        value={q}
        onChange={(e) => {
          setQ(e.target.value)
          setSel(0)
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            const n = achados.length || 1
            setSel((escolhido + (e.key === 'ArrowDown' ? 1 : n - 1)) % n)
            requestAnimationFrame(() => ref.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' }))
          } else if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
            e.preventDefault()
            // Enquanto as páginas não chegam, Enter só vale para um canal: nunca abre a coisa errada.
            if (!buscando || escolhido < canais.length) abrir(achados[escolhido], e.ctrlKey || e.metaKey)
          }
        }}
      />
      <ul role="listbox" id="achados" aria-label="Resultado da busca">
        {achados.map((a, i) => (
          <li
            key={a.chave}
            id={`achado-${i}`}
            role="option"
            aria-selected={i === escolhido}
            onMouseMove={() => setSel(i)}
            onClick={(e) => abrir(a, e.ctrlKey || e.metaKey)}
          >
            <Icone n={a.icone} />
            <span>{a.nome}</span>
            <small>{a.caminho}</small>
            {a.trecho && <Trecho texto={a.trecho} />}
          </li>
        ))}
      </ul>
      <p role="status">
        {paginas.erro && termo && !buscando ? 'Não deu para buscar as páginas.' : buscando ? 'Buscando…' : achados.length ? 'Enter abre · Ctrl+Enter abre em outra aba · Esc fecha' : 'Nada achado.'}
      </p>
      <Lentos />
    </dialog>
  )
}
