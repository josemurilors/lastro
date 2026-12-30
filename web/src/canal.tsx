import { Fragment, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api, ErroApi, explicar, type Informacao, type Item as Resumo, type Salvo } from './api'
import { depoisDoEnvio, deFicha, pareceFicha, suspeitas, esconder, tituloDe, vaoParaOCofre } from './blocos'
import { acharCanal, quemVe, requisitos } from './canais'
import { Aviso, Conferir, dia, Envio, Falha, Link, Situacao, useDados } from './comum'
import { App } from './contexto'
import { Editor, QuemVeASenha, rascunhoDe, VaoParaOCofre } from './editor'
import { Item } from './informacao'
import { assinarCaixas, avisarCaixas, caixas, emEdicao, emEnvio, falhas, rascunhos } from './rascunhos'

type Pagina = { itens: Informacao[]; mais: boolean }

export function Cadeado() {
  return (
    <svg className="cadeado" width="12" height="12" viewBox="0 0 12 12" role="img" aria-label="restrito">
      <path d="M3 5V3.5a3 3 0 0 1 6 0V5h1v6H2V5zm1.5 0h3V3.5a1.5 1.5 0 0 0-3 0z" fill="currentColor" />
    </svg>
  )
}

export function AvisoDeSenha({ r }: { r: Salvo }) {
  const achadas = r.segredos.reduce((n, s) => n + s.encontrada_em.length + s.encontrada_em_outros, 0)
  const fracas = r.segredos.filter((s) => !s.protegida).length
  if (!achadas && !fracas) return null
  return (
    <Aviso>
      {achadas > 0 && <>A senha guardada já estava escrita em outro lugar. Veja em <Link para="/segredos">Segredos</Link> e troque-a no equipamento. </>}
      {fracas > 0 && <>Senha curta ou simples: o filtro não vai barrar se alguém a escrever num texto.</>}
    </Aviso>
  )
}

export function Canal({ id, admin }: { id: number; admin: React.ReactNode }) {
  const { categorias, versao, atualizar, eu, ad } = useContext(App)
  const achado = acharCanal(categorias, id)
  const [lista, setLista] = useState<Informacao[]>()
  const [mais, setMais] = useState(false)
  const [erro, setErro] = useState<ErroApi>()
  const [novas, setNovas] = useState(0)
  const [aberto, setAberto] = useState(emEdicao.get(id))
  const [arquivada, setArquivada] = useState<Informacao>()
  const [resposta, setResposta] = useState<Salvo>()
  const [desfazendo, setDesfazendo] = useState(false)
  const [falhaDesfazer, setFalhaDesfazer] = useState<unknown>()
  const [q, setQ] = useState('')
  const rolagem = useRef<HTMLDivElement>(null)
  /** Para onde rolar depois do próximo desenho: o fim, ou manter a distância até ele. */
  const ancora = useRef<'fim' | number | null>('fim')
  const maior = useRef(0)

  function abrir(o: 'novo' | number | undefined) {
    if (o === undefined) emEdicao.delete(id)
    else emEdicao.set(id, o)
    setAberto(o)
  }
  const noFim = () => {
    const e = rolagem.current
    return !e || e.scrollHeight - e.scrollTop - e.clientHeight < 40
  }

  async function buscar() {
    try {
      const p = await api<Pagina>('GET', `/canais/${id}/informacoes`)
      const chegaram = p.itens.filter((i) => i.id > maior.current).length
      if (maior.current && chegaram && !noFim()) setNovas((n) => n + chegaram)
      else if (noFim()) ancora.current = 'fim'
      maior.current = Math.max(maior.current, ...p.itens.map((i) => i.id))
      // Sem `mais`, o que veio é tudo: guardar o anterior deixaria na tela o que saiu do canal.
      const corte = p.mais ? p.itens[0].id : 0
      // As mais antigas já carregadas ficam; do corte em diante vale o que veio agora.
      setLista((l) => [...(l ?? []).filter((i) => i.id < corte), ...p.itens])
      if (!lista) setMais(p.mais)
      setErro(undefined)
    } catch (e) {
      setErro(e as ErroApi)
    }
  }
  const atual = useRef(buscar)
  atual.current = buscar
  useEffect(() => {
    void atual.current()
    const relogio = setInterval(() => document.visibilityState === 'visible' && void atual.current(), 10_000)
    return () => clearInterval(relogio)
  }, [versao])

  useLayoutEffect(() => {
    const e = rolagem.current
    if (!e || !lista || ancora.current === null) return
    e.scrollTop = ancora.current === 'fim' ? e.scrollHeight : e.scrollHeight - ancora.current
    ancora.current = null
  }, [lista])

  async function anteriores() {
    if (!lista?.length || !mais) return
    setMais(false)
    // Cancelado ou sem rede: o botão volta.
    const p = await api<Pagina>('GET', `/canais/${id}/informacoes?antes=${lista[0].id}`).catch(() => undefined)
    if (!p) return setMais(true)
    const e = rolagem.current!
    ancora.current = e.scrollHeight - e.scrollTop
    setLista((l) => [...p.itens, ...(l ?? [])])
    setMais(p.mais)
  }

  if (!achado) return <p role="status">Canal não encontrado.</p>
  const { grupo, canal } = achado
  const reqs = requisitos(grupo.grupo_leitura, canal.grupo_leitura)

  return (
    <div className="canal">
      <header className="canal-topo">
        <h1>
          {canal.restrito && <Cadeado />} {canal.nome}
        </h1>
        <span className="discreto">{grupo.nome} · {grupo.espaco === 'ia' ? 'só administradores' : quemVe(reqs)}</span>
        {admin}
        <label htmlFor="no-canal" className="so-leitor">Buscar no canal</label>
        <input id="no-canal" type="search" placeholder="Buscar no canal" value={q} onChange={(e) => setQ(e.target.value)} />
      </header>
      <div
        className="rolagem-canal"
        ref={rolagem}
        onScroll={(e) => {
          if (e.currentTarget.scrollTop < 40) void anteriores()
          if (novas && noFim()) setNovas(0)
        }}
      >
        <div className="pagina">
          {q.trim() ? (
            <Busca canal={id} q={q.trim()} />
          ) : !lista ? (
            <Situacao dados={lista} erro={erro} repetir={() => void buscar()} />
          ) : (
            <>
              {erro && <Situacao dados={lista} erro={erro} repetir={() => void buscar()} />}
              {mais && <button type="button" onClick={() => void anteriores()}>Carregar anteriores</button>}
              {!lista.length && <p className="discreto">Nada neste canal ainda. Escreva abaixo ou abra os blocos com o +.</p>}
              {lista.map((i, n) => (
                <Fragment key={i.id}>
                  {(n === 0 || dia(lista[n - 1].criado_em) !== dia(i.criado_em)) && <h3 className="dia">{dia(i.criado_em)}</h3>}
                  <Item
                    info={i}
                    canalId={id}
                    editando={aberto === i.id}
                    editar={(v) => abrir(v ? i.id : undefined)}
                    salvo={setResposta}
                    arquivar={async () => {
                      await api('PUT', `/documentos/${i.id}/arquivado`, { arquivado: true })
                      setArquivada(i)
                      atualizar()
                    }}
                  />
                </Fragment>
              ))}
            </>
          )}
        </div>
      </div>
      {novas > 0 && (
        <button
          type="button"
          className="novas principal"
          onClick={() => {
            rolagem.current!.scrollTop = rolagem.current!.scrollHeight
            setNovas(0)
          }}
        >
          {novas} {novas > 1 ? 'novas informações' : 'nova informação'}
        </button>
      )}
      <div className="pe">
        <div className="pagina">
          {arquivada && (
            <Aviso>
              “{arquivada.titulo}” arquivada.{' '}
              <Envio
                type="button"
                ocupado={desfazendo}
                fazendo="Desfazendo…"
                onClick={async () => {
                  setDesfazendo(true)
                  setFalhaDesfazer(undefined)
                  try {
                    await api('PUT', `/documentos/${arquivada.id}/arquivado`, { arquivado: false })
                    setArquivada(undefined)
                    atualizar()
                  } catch (x) {
                    setFalhaDesfazer(x)
                  }
                  setDesfazendo(false)
                }}
              >
                Desfazer
              </Envio>
            </Aviso>
          )}
          {!!falhaDesfazer && <Falha erro={falhaDesfazer} />}
          {resposta && <AvisoDeSenha r={resposta} />}
          {canal.arquivado_em || grupo.arquivada_em ? (
            <p className="discreto">Canal arquivado.</p>
          ) : aberto === 'novo' ? (
            <Editor
              chave={`novo:${id}`}
              inicial={rascunhoDe('', '', 0)}
              canalId={id}
              salvo={(r) => {
                ancora.current = 'fim'
                setResposta(r)
                abrir(undefined)
              }}
              fechar={() => abrir(undefined)}
            />
          ) : (
            <Caixa
              canalId={id}
              nome={canal.nome}
              semPerguntar={canal.restrito || (grupo.espaco === 'ia' && ad)}
              blocos={(texto) => {
                if (texto.trim() && !rascunhos.has(`novo:${id}`)) {
                  const { titulo, conteudo } = tituloDe(texto)
                  const r = rascunhoDe(titulo, conteudo, 0)
                  if (pareceFicha(texto)) r.blocos = deFicha(conteudo).map((b, k) => ({ ...b, k: -1 - k }))
                  // Passa para os blocos: conta como texto não salvo.
                  rascunhos.set(`novo:${id}`, { ...r, original: '' })
                  caixas.delete(id)
                }
                abrir('novo')
              }}
              editarUltima={() => {
                const minha = [...(lista ?? [])].reverse().find((i) => i.autor.login === eu.login)
                if (minha) abrir(minha.id)
              }}
              enviada={(r) => {
                ancora.current = 'fim'
                setResposta(r)
              }}
            />
          )}
        </div>
      </div>
    </div>
  )
}

function Busca({ canal, q }: { canal: number; q: string }) {
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Resumo[] }>('GET', `/documentos?canal=${canal}&q=${encodeURIComponent(q)}`), `${canal} ${q}`)
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  if (!dados.itens.length) return <p role="status">Nada achado neste canal.</p>
  return (
    <ul>
      {dados.itens.map((d) => (
        <li key={d.id}><Link para={`/documentos/${d.id}`}>{d.titulo}</Link></li>
      ))}
    </ul>
  )
}

function Caixa({ canalId, nome, semPerguntar, blocos, editarUltima, enviada }: {
  canalId: number
  nome: string
  /** O servidor já sabe quem verá uma senha deste canal. */
  semPerguntar: boolean
  blocos: (texto: string) => void
  editarUltima: () => void
  enviada: (r: Salvo) => void
}) {
  const { atualizar } = useContext(App)
  // Fora do componente: ele é desmontado ao trocar de canal, com o envio ainda no ar.
  const texto = useSyncExternalStore(assinarCaixas, () => caixas.get(canalId) ?? '')
  const enviando = useSyncExternalStore(assinarCaixas, () => emEnvio.has(canalId))
  const falha = useSyncExternalStore(assinarCaixas, () => falhas.get(canalId))
  const [grupo, setGrupo] = useState('')
  const [avisar, setAvisar] = useState(false)
  const [ignoradas, setIgnoradas] = useState<string[]>([])
  const escrever = (t: string) => {
    if (t) caixas.set(canalId, t)
    else caixas.delete(canalId)
    avisarCaixas()
  }
  const mudar = (t: string) => {
    // O aviso de que pode já ter sido salvo fica até a caixa esvaziar ou um novo envio.
    if (!t || !falha?.incerto) falhas.delete(canalId)
    escrever(t)
  }
  const linhas = texto.split('\n')
  const claras = suspeitas(texto).filter((n) => !ignoradas.includes(linhas[n]))
  const pedeGrupo = (!semPerguntar && !!vaoParaOCofre(texto)?.length) || falha?.corpo.campo === 'grupo_segredo'

  async function enviar() {
    if (!texto.trim() || emEnvio.has(canalId)) return
    if (claras.length) return setAvisar(true)
    emEnvio.add(canalId)
    falhas.delete(canalId)
    avisarCaixas()
    try {
      const corpo = { ...tituloDe(texto), tipo: 'registro', canal_id: canalId, grupo_segredo: grupo || null }
      const r = await api<Salvo>('POST', '/documentos', corpo)
      escrever(depoisDoEnvio(caixas.get(canalId) ?? '', texto))
      atualizar()
      enviada(r)
    } catch (e) {
      falhas.set(canalId, e as ErroApi)
    } finally {
      emEnvio.delete(canalId)
      avisarCaixas()
    }
  }

  return (
    <form
      className="caixa"
      onSubmit={(e) => {
        e.preventDefault()
        void enviar()
      }}
    >
      <VaoParaOCofre texto={texto} />
      {pedeGrupo && <QuemVeASenha id="caixa-grupo" valor={grupo} mudar={setGrupo} />}
      {avisar &&
        claras.map((n) => (
          <Aviso erro key={n}>
            Parece senha em claro: <code>{linhas[n].split(':')[0]}: ••••</code>{' '}
            <button type="button" onClick={() => mudar(esconder(texto, n))}>Guardar no cofre</button>{' '}
            <button type="button" onClick={() => setIgnoradas([...ignoradas, linhas[n]])}>Não é senha</button>
          </Aviso>
        ))}
      {falha && (
        <Aviso erro>
          {explicar(falha)} {falha.incerto && <Conferir />}
          {falha.corpo.campo && falha.corpo.campo !== 'grupo_segredo' && <Link para="/segredos">Ir para Segredos</Link>}
        </Aviso>
      )}
      <div className="linha-caixa">
        <button type="button" aria-label="Nova informação em blocos" title="Nova informação em blocos" disabled={enviando} onClick={() => blocos(texto)}>+</button>
        <label htmlFor="caixa" className="so-leitor">Escrever em #{nome}</label>
        <textarea
          id="caixa"
          rows={Math.min(linhas.length, 8)}
          value={texto}
          placeholder={`Escrever em #${nome}`}
          onChange={(e) => mudar(e.target.value)}
          onPaste={(e) => {
            const colado = e.clipboardData.getData('text')
            if (!texto && pareceFicha(colado)) {
              e.preventDefault()
              blocos(colado)
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault()
              void enviar()
            } else if (e.key === 'ArrowUp' && !texto) {
              e.preventDefault()
              editarUltima()
            }
          }}
        />
        <Envio className="principal" ocupado={enviando} fazendo="Enviando…">Enviar</Envio>
      </div>
    </form>
  )
}
