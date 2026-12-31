import { type ReactNode, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { api, type Canal, type Documento, ErroApi, explicar, type Revisao, type Salvo } from './api'
import { ESPACOS, visiveis } from './arvore'
import { idsDeSecao } from './blocos'
import { Calado } from './calado'
import { acharCanal, enderecoDo, nomeDoGrupo } from './canais'
import { AvisoDeSenha, TIPOS } from './canal'
import { Aviso, Contagem, Conferir, dia, Dialogo, Envio, Etiqueta, Falha, Link, nome, quando, Relativo, Situacao, useDados } from './comum'
import { Conteudo } from './conteudo'
import { App } from './contexto'
import { Diff } from './diff'
import { buscarDiff } from './diffs'
import { Editor, rascunhoDeDocumento } from './editor'
import { useGravar } from './gravar'
import { Cadeado, Icone } from './icones'
import { Referencias } from './markdown'
import { rascunhos, sujo } from './rascunhos'
import { guardar, ir, irASecao } from './rota'
import { Divisor, gravar, Janela, ler, Tela, useGuardado } from './tela'

const CABE_PAINEL = matchMedia('(min-width: 768px)')

export type Modo = 'ler' | 'editar' | 'historico' | 'diff'

/** Uma página: cabeçalho, corpo (leitura, edição, histórico ou comparação), contexto e painel. */
export function Pagina({ id, modo, de, ate, citada, resposta, salvo, aoAbrir }: {
  id: string
  modo: Modo
  de: number
  ate: number
  /** Versão que a citação aberta leu; zero sem citação. */
  citada: number
  /** O que o servidor disse do último salvamento, para o aviso de senha. */
  resposta?: Salvo
  salvo: (r: Salvo) => void
  aoAbrir: (p: { id: string; canal: number }) => void
}) {
  const { categorias, versao, atualizar, eu } = useContext(App)
  const { alternarCtx } = useContext(Janela)
  const { dados: d, erro, recarregar } = useDados(() => api<Documento>('GET', `/documentos/${id}`), `${id} ${versao}`)
  const revisoes = useDados(() => api<{ itens: Revisao[] }>('GET', `/documentos/${id}/revisoes`), `${id} ${versao}`)
  const [aberto, setAberto] = useGuardado('painel', false)
  const [altura, setAltura] = useGuardado('painel.altura', 320)
  const [versaoNoPainel, setVersaoNoPainel] = useState<number>()

  useEffect(() => {
    if (!d) return
    document.title = `${d.titulo} · Lastro`
    const chave = `abertas.${eu.login}`
    gravar(chave, [d.id, ...ler<number[]>(chave, []).filter((n) => n !== d.id)].slice(0, 8))
  }, [d?.id, d?.titulo])
  useEffect(() => void (d && aoAbrir({ id, canal: d.canal_id })), [id, d?.canal_id])

  useEffect(() => {
    if (modo !== 'editar') return
    guardar(() => {
      const r = rascunhos.get(`doc:${id}`)
      return !r || !sujo(r) || confirm('Há texto não salvo. Sair mesmo assim? O rascunho fica guardado nesta aba.')
    })
    return () => guardar(null)
  }, [modo, id])

  if (!d)
    return (
      <Tela>
        <div className="miolo">
          <Situacao dados={d} erro={erro} repetir={recarregar} />
        </div>
      </Tela>
    )

  const achado = acharCanal(categorias, d.canal_id)
  const espaco = achado?.grupo.espaco ?? (d.espaco === 'ia' ? 'ia' : 'humano')
  const itens = revisoes.dados?.itens
  const criador = itens?.at(-1)?.autor
  const naoRevisado = d.estado_revisao === 'nao_revisado'
  const estado = d.arquivado_em ? 'Arquivado' : naoRevisado ? 'Não revisado' : 'Vigente'
  const noPainel = Math.min(versaoNoPainel ?? d.numero, d.numero)
  const comparar = (n: number) => {
    // No celular não cabem os dois: a comparação abre na tela dela.
    if (!CABE_PAINEL.matches) return ir(`${caminhoBase}/diff?de=${n - 1}&ate=${n}`)
    setVersaoNoPainel(n)
    setAberto(true)
  }
  // Próxima e anterior seguem a ordem da árvore dentro do canal.
  const caminhoBase = `/documentos/${d.id}`

  return (
    <>
      <Tela ramo={espaco}>
        <header className="cabecalho">
          <nav aria-label="Caminho">
            <ol className="caminho">
              <li className={`marca-ramo ramo-${espaco}`}>
                <Icone n={espaco} /> {ESPACOS[espaco]}
              </li>
              {achado && (
                <>
                  <li>{nomeDoGrupo(categorias, achado.grupo)}</li>
                  <li>
                    <Link para={enderecoDo(achado.canal)}>{achado.canal.nome}</Link>
                    {achado.canal.restrito && <Cadeado />}
                  </li>
                </>
              )}
            </ol>
          </nav>
          <h1>{d.titulo}</h1>
          <p className="meta">
            <span>{TIPOS[d.tipo] ?? d.tipo}</span>
            <b>{estado}</b>
            {achado?.canal.restrito && <b>Restrito</b>}
            {criador && <span title={`registrado por ${nome(criador)}`}>{criador.login}{!criador.ativo && ' (desativado)'}</span>}
            <span>
              alterado por {nome(d.autor)} <Relativo em={d.criada_em} />
            </span>
            <span className="mono">r{d.numero}</span>
            <span
              className={`marca-ramo com-dica ramo-${espaco}`}
              tabIndex={0}
              data-dica={espaco === 'ia' ? 'Escrito por IA; confira antes de usar' : 'A IA lê, mas não altera'}
            >
              <Icone n={espaco} /> {espaco === 'ia' ? (naoRevisado ? 'IA · não revisado' : 'IA') : 'Humanos'}
            </span>
          </p>
          <div className="acoes">
            {modo !== 'ler' && <Link className="botao plano" para={caminhoBase}>Ler</Link>}
            <button type="button" className="plano" aria-keyshortcuts="e" title="Editar (E)" aria-pressed={modo === 'editar'} onClick={() => ir(`${caminhoBase}/editar`)}>
              <Icone n="editar" /> Editar
            </button>
            <button type="button" className="plano" aria-keyshortcuts="h" title="Histórico (H)" aria-pressed={modo === 'historico'} onClick={() => ir(`${caminhoBase}/historico`)}>
              <Icone n="historico" /> Histórico
            </button>
            {modo === 'ler' && (
              <button type="button" className="plano" aria-keyshortcuts="d" title="Comparar com a anterior (D)" aria-label="Comparar com a anterior" aria-expanded={CABE_PAINEL.matches ? aberto : undefined} onClick={() => (aberto && CABE_PAINEL.matches ? setAberto(false) : comparar(d.numero))}>
                <Icone n="comparar" /> Comparar
              </button>
            )}
            <Acoes d={d} />
          </div>
          <div className="acoes extras">
            <Vizinhas d={d} />
            <button type="button" className="plano so-icone" aria-keyshortcuts="]" title="Contexto (])" aria-label="Contexto" onClick={alternarCtx}>
              <Icone n="lateral" />
            </button>
          </div>
        </header>
        <div className="miolo">
          {erro && <Situacao dados={d} erro={erro} repetir={recarregar} />}
          {resposta && <AvisoDeSenha r={resposta} />}
          {modo === 'ler' && citada > 0 && citada < d.numero && (
            <p className="aviso" role="note">
              Citada na r{citada}; esta é a r{d.numero}. <Link para={`${caminhoBase}/diff?de=${citada}&ate=${d.numero}`}>Ver o que mudou</Link>
            </p>
          )}
          {modo === 'ler' && espaco === 'ia' && naoRevisado && !d.arquivado_em && <Revisar d={d} />}
          {d.arquivado_em && <Desarquivar id={d.id} titulo={d.titulo} />}
          {modo === 'editar' ? (
            <Edicao
              id={d.id}
              canalId={d.canal_id}
              salvo={(r) => (guardar(null), salvo(r), ir(caminhoBase))}
              fechar={() => ir(caminhoBase)}
            />
          ) : modo === 'historico' ? (
            <Historico id={id} />
          ) : modo === 'diff' ? (
            <Comparacao id={id} de={de} ate={ate} />
          ) : (
            <div className="documento">
              <Conteudo texto={d.conteudo} />
            </div>
          )}
        </div>
      </Tela>
      <aside className="contexto" aria-label="Contexto">
        <button type="button" className="plano fechar" onClick={alternarCtx}>
          <Icone n="fechar" /> Fechar contexto
        </button>
        {modo === 'ler' && <Indice texto={d.conteudo} />}
        <section>
          <h2>Versão</h2>
          <div className="calado-atual"><Calado texto={String(d.numero)} /></div>
          <dl className="versao">
            <dt>Número</dt>
            <dd className="mono">r{d.numero}</dd>
            <dt>Autor</dt>
            <dd>{nome(d.autor)}</dd>
            <dt>Data</dt>
            <dd>{quando(d.criada_em)}</dd>
            {d.resumo && (
              <>
                <dt>Motivo</dt>
                <dd>{d.resumo}</dd>
              </>
            )}
          </dl>
          <ul className="versoes">
            {itens?.slice(0, 5).map((r) => (
              <li key={r.numero}>
                <button type="button" aria-label={`r${r.numero} · ${r.autor.login}, comparar com a anterior`} onClick={() => (modo === 'ler' ? comparar(r.numero) : ir(`${caminhoBase}/diff?de=${r.numero - 1}&ate=${r.numero}`))}>
                  <span>r{r.numero} · {r.autor.login}{r.autor.ia && ' · IA'}</span>
                  <span>{new Date(r.criada_em).toLocaleDateString('pt-BR')}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
        <Fontes fontes={d.fontes} />
        <ApontaPara links={d.links} />
      </aside>
      {aberto && modo === 'ler' && (
        <section className="painel" aria-label="Comparação de versões" style={{ height: altura }}>
          <Divisor classe="divisor-painel" rotulo="Altura do painel de comparação" valor={altura} min={200} max={Math.round(innerHeight * 0.6)} sinal={-1} mudar={setAltura} />
          <div className="painel-topo">
            <h2>Comparar r{noPainel - 1} com r{noPainel}</h2>
            <Link para={`${caminhoBase}/diff?de=${noPainel - 1}&ate=${noPainel}`}>Abrir comparação</Link>
            <button type="button" className="plano so-icone" aria-label="Fechar painel" onClick={() => setAberto(false)}>
              <Icone n="fechar" />
            </button>
          </div>
          <div className="painel-corpo" tabIndex={0}>
            <Previa id={d.id} de={noPainel - 1} ate={noPainel} />
          </div>
        </section>
      )}
    </>
  )
}

function Previa({ id, de, ate }: { id: number; de: number; ate: number }) {
  const { dados, erro, recarregar } = useDados(() => buscarDiff(id, de, ate), `${id} ${de} ${ate}`)
  return dados ? <Diff blocos={dados} /> : <Situacao dados={dados} erro={erro} repetir={recarregar} />
}

/** "Nesta página": os `##` e `###` desenhados, com a seção lida marcada. Some com menos de dois. */
function Indice({ texto }: { texto: string }) {
  const [titulos, setTitulos] = useState<{ id: string; nome: string; nivel: number }[]>([])
  const [atual, setAtual] = useState('')
  useLayoutEffect(() => {
    const nos = [...document.querySelectorAll<HTMLElement>('.documento .markdown :is(h2, h3)')]
    const ids = idsDeSecao(nos.map((n) => n.textContent ?? ''))
    nos.forEach((n, i) => {
      n.id = ids[i]
      n.querySelector('a')!.setAttribute('href', `#${ids[i]}`)
    })
    setTitulos(nos.map((n) => ({ id: n.id, nome: n.textContent ?? '', nivel: Number(n.tagName[1]) })))
    irASecao()
    const rolagem = document.querySelector('.leitura')!
    const marcar = () => {
      const topo = rolagem.getBoundingClientRect().top + 80
      setAtual((nos.filter((n) => n.getBoundingClientRect().top <= topo).at(-1) ?? nos[0])?.id ?? '')
    }
    marcar()
    rolagem.addEventListener('scroll', marcar, { passive: true })
    return () => rolagem.removeEventListener('scroll', marcar)
  }, [texto])
  if (titulos.length < 2) return null
  return (
    <section>
      <h2>Nesta página</h2>
      <nav className="indice" aria-label="Nesta página">
        <ul>
          {titulos.map((t) => (
            <li key={t.id}>
              <a href={`#${t.id}`} className={`nivel-${t.nivel}`} aria-current={atual === t.id ? 'location' : undefined}>{t.nome}</a>
            </li>
          ))}
        </ul>
      </nav>
    </section>
  )
}

/** De onde a IA tirou o que guardou, cada uma na versão que ela leu. */
function Fontes({ fontes }: { fontes: Documento['fontes'] }) {
  if (!fontes.length) return null
  return (
    <section>
      <h2>Fontes</h2>
      <ul>
        {fontes.map((f) => (
          <li key={`${f.id} ${f.revisao}`}>
            <Link para={`/documentos/${f.id}?v=${f.revisao}`}>{f.titulo}</Link> <small>r{f.revisao}{f.atual > f.revisao && ' · mudou desde então'}</small>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** Só destinos que o servidor devolveu, isto é, que a pessoa vê. Os outros não são nem contados. */
function ApontaPara({ links }: { links: Documento['links'] }) {
  const vistos = links.filter((l) => l.destino_id !== null)
  if (!vistos.length) return null
  return (
    <section>
      <h2>Aponta para</h2>
      <ul>
        {vistos.map((l) => (
          <li key={l.texto}><Link para={`/documentos/${l.destino_id}`}>{l.texto}</Link></li>
        ))}
      </ul>
    </section>
  )
}

function Vizinhas({ d }: { d: Documento }) {
  const { versao } = useContext(App)
  const { documentos } = useContext(Referencias)
  // A lista da sessão já vem só com o que a pessoa vê.
  const lista = documentos.filter((x) => x.canal_id === d.canal_id && !x.arquivado_em)
  const i = lista.findIndex((x) => x.id === d.id)
  const botao = (j: number, tecla: 'j' | 'k', rotulo: string) => (
    <button type="button" className="plano so-icone" key={`${tecla}${versao}`} aria-keyshortcuts={tecla} title={`${rotulo} (${tecla.toUpperCase()})`} aria-label={rotulo} disabled={i < 0 || !lista[j]} onClick={() => ir(`/documentos/${lista[j].id}`)}>
      <Icone n={tecla === 'k' ? 'acima' : 'abaixo'} />
    </button>
  )
  return (
    <>
      {botao(i - 1, 'k', 'Página anterior')}
      {botao(i + 1, 'j', 'Próxima página')}
    </>
  )
}

/** Ações menos usadas. */
function Acoes({ d }: { d: Documento }) {
  const { atualizar } = useContext(App)
  const [copiado, setCopiado] = useState('')
  const [mover, setMover] = useState(false)
  const [arquivando, setArquivando] = useState(false)
  const [falha, setFalha] = useState<unknown>()
  return (
    <>
      <Mais titulo={d.titulo}>
        {(fechar) => (
          <>
            <button
              type="button"
              aria-label={`Copiar link de ${d.titulo}`}
              onClick={() =>
                navigator.clipboard.writeText(`${location.origin}/documentos/${d.id}`).then(
                  () => setCopiado('Link copiado'),
                  () => setCopiado('Não deu para copiar'),
                )
              }
            >
              {copiado || 'Copiar link'}
            </button>
            <button type="button" aria-label={`Mover ${d.titulo}`} onClick={() => (fechar(), setMover(true))}>Mover</button>
            <button type="button" onClick={() => (fechar(), print())}>Imprimir</button>
            {!d.arquivado_em && (
              <Envio
                type="button"
                ocupado={arquivando}
                fazendo="Arquivando…"
                aria-label={`${arquivando ? 'Arquivando' : 'Arquivar'} ${d.titulo}`}
                onClick={async () => {
                  setArquivando(true)
                  setFalha(undefined)
                  try {
                    await api('PUT', `/documentos/${d.id}/arquivado`, { arquivado: true })
                    atualizar()
                  } catch (e) {
                    setFalha(e)
                  }
                  setArquivando(false)
                }}
              >
                Arquivar
              </Envio>
            )}
          </>
        )}
      </Mais>
      {!!falha && <Falha erro={falha} />}
      {mover && <Mover id={d.id} de={d.canal_id} fechar={() => setMover(false)} />}
    </>
  )
}

/** `fechar` devolve o foco ao botão, para um diálogo aberto em seguida voltar a ele. */
function Mais({ titulo, children }: { titulo: string; children: (fechar: () => void) => ReactNode }) {
  const [aberto, setAberto] = useState(false)
  const ref = useRef<HTMLSpanElement>(null)
  const botao = useRef<HTMLButtonElement>(null)
  const fechar = () => {
    botao.current!.focus()
    setAberto(false)
  }
  // Clique fora: o Safari não foca botão, então só a perda de foco não basta.
  useEffect(() => {
    if (!aberto) return
    const fora = (e: PointerEvent) => !ref.current!.contains(e.target as Node) && setAberto(false)
    addEventListener('pointerdown', fora)
    return () => removeEventListener('pointerdown', fora)
  }, [aberto])
  return (
    <span
      className="mais-acoes"
      ref={ref}
      onBlur={(e) => e.relatedTarget && !e.currentTarget.contains(e.relatedTarget) && setAberto(false)}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || !aberto) return
        e.preventDefault()
        e.stopPropagation()
        fechar()
      }}
    >
      <button type="button" className="plano so-icone" ref={botao} aria-expanded={aberto} aria-label={`Mais ações de ${titulo}`} title="Mais" onClick={() => setAberto(!aberto)}>
        <Icone n="mais" />
      </button>
      {aberto && <span className="lista-mais">{children(fechar)}</span>}
    </span>
  )
}

function Desarquivar({ id, titulo }: { id: number; titulo: string }) {
  const { atualizar } = useContext(App)
  const [enviando, setEnviando] = useState(false)
  const [falha, setFalha] = useState<unknown>()
  return (
    <>
      <Aviso>
        “{titulo}” arquivada.{' '}
        <Envio
          type="button"
          ocupado={enviando}
          fazendo="Desfazendo…"
          onClick={async () => {
            setEnviando(true)
            setFalha(undefined)
            try {
              await api('PUT', `/documentos/${id}/arquivado`, { arquivado: false })
              atualizar()
            } catch (x) {
              setFalha(x)
            }
            setEnviando(false)
          }}
        >
          Desfazer
        </Envio>
      </Aviso>
      {!!falha && <Falha erro={falha} />}
    </>
  )
}

/** Mover da IA para Humanos é o que registra a revisão. Só para quem escreve nas duas pontas. */
function Revisar({ d }: { d: Documento }) {
  const { categorias } = useContext(App)
  const [aberto, setAberto] = useState(false)
  const pode = (acharCanal(categorias, d.canal_id)?.canal.nivel ?? 0) >= 2 && visiveis(categorias, 'humano').some((g) => g.canais.some(recebe))
  return (
    <div className="aviso revisar">
      <span>Escrito por IA. Confira antes de usar.</span>
      {pode && <button type="button" onClick={() => setAberto(true)}>Revisar e mover para Humanos</button>}
      {aberto && <Mover id={d.id} de={d.canal_id} revisar fechar={() => setAberto(false)} />}
    </div>
  )
}

const recebe = (c: Canal) => c.nivel >= 2 && !c.arquivado_em

function Mover({ id, de, revisar, fechar }: { id: number; de: number; revisar?: boolean; fechar: () => void }) {
  const { categorias, atualizar } = useContext(App)
  const [para, setPara] = useState<number>()
  const origem = acharCanal(categorias, de)?.grupo.espaco
  const destino = acharCanal(categorias, para)?.grupo.espaco
  const { gravar, ocupado, dialogos } = useGravar(
    revisar || (origem === 'ia' && destino === 'humano')
      ? 'Vai com todo o histórico, inclusive revisões antigas, e você fica registrado como quem revisou.'
      : 'Vai com todo o histórico, inclusive revisões antigas. As senhas continuam só para quem já podia vê-las.',
  )
  return (
    <Dialogo titulo={revisar ? 'Revisar e mover para Humanos' : 'Mover informação'} fechar={fechar}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          const canal_id = Number(new FormData(e.currentTarget).get('canal'))
          void gravar('PUT', `/documentos/${id}/canal`, { canal_id }, () => {
            atualizar()
            fechar()
          })
        }}
      >
        <label htmlFor="destino">Canal de destino</label>
        <select id="destino" name="canal" required onChange={(e) => setPara(Number(e.target.value))}>
          {revisar && <option value="">Escolha…</option>}
          {(revisar ? (['humano'] as const) : (['humano', 'ia'] as const)).flatMap((e) => visiveis(categorias, e)).map((g) => (
            <optgroup key={g.id} label={`${g.espaco === 'ia' ? 'IA · ' : ''}${nomeDoGrupo(categorias, g)}`}>
              {g.canais.filter((c) => c.id !== de && (revisar ? recebe(c) : !c.arquivado_em)).map((c) => <option key={c.id} value={c.id}>{c.nome}</option>)}
            </optgroup>
          ))}
        </select>
        {dialogos}
        <div className="acoes">
          <Envio className="principal" ocupado={ocupado} fazendo="Movendo…">Mover</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}

/** O editor de blocos sobre a versão atual, no lugar do corpo. */
function Edicao({ id, canalId, salvo, fechar }: { id: number; canalId: number; salvo: (r: Salvo) => void; fechar: () => void }) {
  const chave = `doc:${id}`
  const { dados, erro, recarregar } = useDados(async () => {
    const guardado = rascunhos.get(chave)
    // Rascunho sem mudança é descartado: pode estar sobre uma versão velha.
    return guardado && sujo(guardado) ? guardado : (rascunhos.delete(chave), rascunhoDeDocumento(await api<Documento>('GET', `/documentos/${id}`)))
  }, chave)
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  return <Editor chave={chave} inicial={dados} id={id} canalId={canalId} salvo={salvo} fechar={fechar} />
}

function Historico({ id }: { id: string }) {
  const { versao, atualizar } = useContext(App)
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Revisao[] }>('GET', `/documentos/${id}/revisoes`), `${id} ${versao}`)
  const [escolha, setEscolha] = useState<{ de?: number; ate?: number }>({})
  const [restaurar, setRestaurar] = useState<number>()
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const atual = dados.itens[0]
  const de = escolha.de ?? Math.max(atual.numero - 1, 1)
  const ate = escolha.ate ?? atual.numero

  return (
    <>
      <h2>Histórico</h2>
      <div className="rolagem">
        {/* Os papéis explícitos mantêm a tabela para o leitor de tela quando o CSS a empilha. */}
        <table role="table" className="tabela empilha historico">
          <thead role="rowgroup">
            <tr role="row"><th role="columnheader">De</th><th role="columnheader">Até</th><th role="columnheader">Revisão</th><th role="columnheader">Mudança</th><th role="columnheader"><span className="so-leitor">Ações</span></th></tr>
          </thead>
          <tbody role="rowgroup">
            {dados.itens.map((r) => (
              <tr role="row" key={r.numero}>
                <td role="cell"><input type="radio" name="de" aria-label={`comparar de r${r.numero}`} checked={de === r.numero} onChange={() => setEscolha({ de: r.numero, ate })} /></td>
                <td role="cell"><input type="radio" name="ate" aria-label={`comparar até r${r.numero}`} checked={ate === r.numero} onChange={() => setEscolha({ de, ate: r.numero })} /></td>
                <td role="cell">
                  <Etiqueta numero={r.numero} autor={r.autor} em={r.criada_em} />
                  <div className="discreto">{dia(r.criada_em)}</div>
                </td>
                <td role="cell">
                  <Contagem mais={r.linhas_mais} menos={r.linhas_menos} />
                  <div>{r.restaurada_de ? `restaurou r${r.restaurada_de}. ` : ''}{r.resumo}</div>
                </td>
                <td role="cell">
                  {r !== atual && !r.expurgada && (
                    <button type="button" aria-label={`Restaurar r${r.numero}`} onClick={() => setRestaurar(r.numero)}>Restaurar</button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="acoes">
        <button type="button" className="principal" disabled={de === ate} aria-describedby={de === ate ? 'iguais' : undefined} onClick={() => ir(`/documentos/${id}/diff?de=${de}&ate=${ate}`)}>
          Comparar r{de} com r{ate}
        </button>
        {de === ate && <span id="iguais" className="discreto">{dados.itens.length < 2 ? 'Só há uma versão.' : 'Escolha duas versões diferentes.'}</span>}
      </div>
      {restaurar !== undefined && (
        <Restaurar
          id={id}
          numero={restaurar}
          atual={atual.numero}
          fechar={() => setRestaurar(undefined)}
          feito={() => {
            setRestaurar(undefined)
            atualizar()
            ir(`/documentos/${id}`)
          }}
        />
      )}
    </>
  )
}

function Restaurar({ id, numero, atual, fechar, feito }: { id: string; numero: number; atual: number; fechar: () => void; feito: () => void }) {
  const { atualizar } = useContext(App)
  const { dados, erro, recarregar } = useDados(() => buscarDiff(id, atual, numero), `${id} ${atual} ${numero}`)
  const [falha, setFalha] = useState<string>()
  const [incerto, setIncerto] = useState(false)
  const [enviando, setEnviando] = useState(false)
  return (
    <Dialogo titulo={`Restaurar r${numero}`} fechar={fechar}>
      <p>Cria uma revisão nova com o texto da r{numero}. Nada é apagado. O que muda em relação à r{atual}:</p>
      {dados ? <Diff blocos={dados} /> : <Situacao dados={dados} erro={erro} repetir={recarregar} />}
      {falha && <Aviso erro>{falha} {incerto && <Conferir />}</Aviso>}
      <div className="acoes">
        <Envio
          type="button"
          className="principal"
          ocupado={enviando}
          fazendo="Restaurando…"
          disabled={!dados}
          onClick={async () => {
            setEnviando(true)
            try {
              await api('POST', `/documentos/${id}/restaurar`, { numero, base_numero: atual })
              feito()
            } catch (x) {
              const mudou = x instanceof ErroApi && x.status === 409
              if (mudou) atualizar()
              setFalha(mudou ? 'O documento mudou agora há pouco. Feche e confira de novo.' : explicar(x))
              setIncerto(x instanceof ErroApi && x.incerto)
              setEnviando(false)
            }
          }}
        >
          Restaurar r{numero}
        </Envio>
        <button type="button" onClick={fechar}>Manter como está</button>
      </div>
    </Dialogo>
  )
}

/** A comparação em tela cheia, com endereço próprio. */
function Comparacao({ id, de, ate }: { id: string; de: number; ate: number }) {
  const { dados, erro, recarregar } = useDados(
    () => Promise.all([buscarDiff(id, de, ate), api<{ itens: Revisao[] }>('GET', `/documentos/${id}/revisoes`)]),
    `${id} ${de} ${ate}`,
  )
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const [blocos, { itens }] = dados
  const antes = itens.find((r) => r.numero === de)
  const depois = itens.find((r) => r.numero === ate)
  return (
    <>
      <p><Link para={`/documentos/${id}`}>Voltar à informação</Link></p>
      <p>
        {antes ? <Etiqueta numero={antes.numero} autor={antes.autor} em={antes.criada_em} /> : <span className="etiqueta">vazio</span>}
        {' '}<span aria-label="para">→</span>{' '}
        {depois && <Etiqueta numero={depois.numero} autor={depois.autor} em={depois.criada_em} />}
      </p>
      {antes && depois && antes.titulo !== depois.titulo && (
        <p>Título: <del>{antes.titulo}</del> → <ins>{depois.titulo}</ins></p>
      )}
      <Diff blocos={blocos} />
    </>
  )
}
