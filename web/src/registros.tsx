import { useState } from 'react'
import { api, type Autor } from './api'
import { Aviso, dia, Envio, Falha, hora, Link, nome, quando, Situacao, useDados } from './comum'
import { ir, useRota } from './rota'

type Registro = {
  seq: number
  quando: string
  acao: string
  frase: string | null
  detalhes: { origem?: string; campo?: string }
  ator: Autor | null
  alvo: { texto: string | null; link?: string } | null
  complemento: string | null
}
type Pagina = { itens: Registro[]; proximo: number | null }
type Sistema = { cofre: boolean; ad: boolean; copia: string | null; copia_falhou: string | null; ad_conferido: string | null }

const TIPOS = [
  ['entradas', 'Entradas'],
  ['documentos', 'Documentos'],
  ['senhas', 'Senhas'],
  ['permissoes', 'Permissões'],
  ['pacotes', 'Pacotes'],
  ['barrados', 'Barrados'],
  ['tokens', 'Tokens'],
  ['ia', 'IA'],
]

/** Os filtros do endereço, no formato da API: as datas viram instantes do fuso de quem olha. */
function filtro(busca: URLSearchParams) {
  const instante = (dataLocal: string, dias: number) => {
    const d = new Date(`${dataLocal}T00:00`)
    d.setDate(d.getDate() + dias)
    return Number.isNaN(d.getTime()) ? undefined : d.toISOString()
  }
  const [pessoa, tipo, de, ate] = ['pessoa', 'tipo', 'de', 'ate'].map((c) => busca.get(c) ?? '')
  return {
    pessoa: pessoa ? Number(pessoa) : undefined,
    tipo: tipo || undefined,
    de: de ? instante(de, 0) : undefined,
    ate: ate ? instante(ate, 1) : undefined,
  }
}

export function Registros() {
  const { busca } = useRota()
  const f = filtro(busca)
  const consulta = new URLSearchParams(Object.entries(f).flatMap(([c, v]) => (v === undefined ? [] : [[c, String(v)]]))).toString()
  return (
    <>
      <h1>Registros</h1>
      <Estado />
      <h2>Atividade</h2>
      <Filtros busca={busca} />
      <Baixar filtro={f} />
      {/* A chave recomeça a lista quando o filtro muda, sem sobrar página do filtro anterior. */}
      <Atividade key={consulta} consulta={consulta} />
    </>
  )
}

function Estado() {
  const { dados: s, erro, recarregar } = useDados(() => api<Sistema>('GET', '/auditoria/sistema'), '')
  const [cadeia, setCadeia] = useState<string>('não sei (ainda não conferida)')
  const [conferindo, setConferindo] = useState(false)
  async function conferir() {
    setConferindo(true)
    try {
      const { quebrada_em } = await api<{ quebrada_em: number | null }>('GET', '/auditoria/integridade')
      setCadeia(quebrada_em === null ? `íntegra, conferida às ${hora(new Date().toISOString())}` : `Atenção: a cadeia quebra no evento ${quebrada_em}`)
    } catch {
      setCadeia('não sei (a conferência falhou)')
    }
    setConferindo(false)
  }
  const adAtrasado = s?.ad_conferido && Date.now() - new Date(s.ad_conferido).getTime() > 3_600_000
  return (
    <section aria-label="Sistema">
      <h2>Sistema</h2>
      {!s ? (
        <Situacao dados={s} erro={erro} repetir={recarregar} />
      ) : (
        <dl className="sistema">
          <dt>Auditoria</dt>
          <dd>
            <span role="status">{cadeia}</span>{' '}
            <Envio type="button" ocupado={conferindo} fazendo="Conferindo…" onClick={() => void conferir()}>Conferir</Envio>
          </dd>
          <dt>Cofre</dt>
          <dd>{s.cofre ? 'aberto' : 'Atenção: indisponível'}</dd>
          <dt>Última cópia boa</dt>
          <dd>
            {s.copia ? quando(s.copia) : 'não sei (nenhuma registrada)'}
            {s.copia_falhou && <div>Atenção: a cópia falhou em {quando(s.copia_falhou)}</div>}
          </dd>
          {s.ad && (
            <>
              <dt>Última conferência com o AD</dt>
              <dd>
                {!s.ad_conferido ? 'não sei' : adAtrasado ? `Atenção: atrasada, ${quando(s.ad_conferido)}` : quando(s.ad_conferido)}
              </dd>
            </>
          )}
        </dl>
      )}
    </section>
  )
}

function Filtros({ busca }: { busca: URLSearchParams }) {
  const { dados } = useDados(() => api<{ itens: (Autor & { id: number })[] }>('GET', '/auditoria/pessoas'), '')
  const mudar = (campo: string, valor: string) => {
    const nova = new URLSearchParams(busca)
    if (valor) nova.set(campo, valor)
    else nova.delete(campo)
    ir(nova.size ? `/registros?${nova}` : '/registros')
  }
  const campo = (id: string) => ({ id: `r-${id}`, value: busca.get(id) ?? '', onChange: (e: { target: { value: string } }) => mudar(id, e.target.value) })
  return (
    <form className="filtros" onSubmit={(e) => e.preventDefault()}>
      <label>
        Pessoa
        <select {...campo('pessoa')}>
          <option value="">Todas</option>
          {dados?.itens.map((p) => <option key={p.id} value={p.id}>{nome(p)}</option>)}
        </select>
      </label>
      <label>
        Tipo
        <select {...campo('tipo')}>
          <option value="">Todos</option>
          {TIPOS.map(([v, t]) => <option key={v} value={v}>{t}</option>)}
        </select>
      </label>
      <label>De <input type="date" {...campo('de')} /></label>
      <label>Até <input type="date" {...campo('ate')} /></label>
    </form>
  )
}

function Baixar({ filtro }: { filtro: object }) {
  const [erro, setErro] = useState<unknown>()
  const [baixando, setBaixando] = useState(false)
  async function baixar() {
    setBaixando(true)
    setErro(undefined)
    try {
      const { csv } = await api<{ csv: string }>('POST', '/auditoria/csv', filtro)
      const a = document.createElement('a')
      // A marca de ordem de bytes faz a planilha ler os acentos.
      a.href = URL.createObjectURL(new Blob(['\ufeff', csv], { type: 'text/csv' }))
      a.download = 'registros.csv'
      a.click()
      URL.revokeObjectURL(a.href)
    } catch (e) {
      setErro(e)
    }
    setBaixando(false)
  }
  return (
    <p>
      <Envio type="button" ocupado={baixando} fazendo="Preparando…" onClick={() => void baixar()}>Baixar CSV</Envio>{' '}
      <span className="discreto">Até 10.000 linhas do que está filtrado.</span>
      {!!erro && <Falha erro={erro} />}
    </p>
  )
}

function Atividade({ consulta }: { consulta: string }) {
  const { dados, erro, recarregar } = useDados(() => api<Pagina>('GET', `/auditoria?${consulta}`), consulta)
  const [antigas, setAntigas] = useState<Pagina>()
  const [buscando, setBuscando] = useState(false)
  const [falha, setFalha] = useState<unknown>()
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const itens = [...dados.itens, ...(antigas?.itens ?? [])]
  const proximo = antigas ? antigas.proximo : dados.proximo
  if (!itens.length) return <p className="discreto">Nada registrado com esses filtros.</p>

  async function mais() {
    setBuscando(true)
    setFalha(undefined)
    try {
      const p = await api<Pagina>('GET', `/auditoria?${consulta}&antes=${proximo}`)
      setAntigas({ itens: [...(antigas?.itens ?? []), ...p.itens], proximo: p.proximo })
    } catch (e) {
      setFalha(e)
    }
    setBuscando(false)
  }

  // Falhas de entrada seguidas da mesma origem viram um grupo.
  const grupos: Registro[][] = []
  for (const i of itens) {
    const anterior = grupos.at(-1)?.[0]
    if (i.acao === 'sessao.falhou' && anterior?.acao === i.acao && anterior.detalhes.origem === i.detalhes.origem) grupos.at(-1)!.push(i)
    else grupos.push([i])
  }

  return (
    <>
      <ul className="registros">
        {grupos.map((g) =>
          g.length === 1 ? (
            <Linha key={g[0].seq} r={g[0]} />
          ) : (
            <li key={g[0].seq}>
              <details>
                <summary>{g.length} falhas de entrada seguidas da mesma origem, a última {quando(g[0].quando)}</summary>
                <ul className="registros">{g.map((r) => <Linha key={r.seq} r={r} />)}</ul>
              </details>
            </li>
          ),
        )}
      </ul>
      {!!falha && <Falha erro={falha} />}
      {proximo !== null && (
        <Envio type="button" ocupado={buscando} fazendo="Buscando…" onClick={() => void mais()}>Mais antigos</Envio>
      )}
      {proximo === null && <Aviso>Não há registros mais antigos.</Aviso>}
    </>
  )
}

function Linha({ r }: { r: Registro }) {
  return (
    <li>
      <span className="etiqueta">{dia(r.quando)} {hora(r.quando)}</span>{' '}
      <strong>{r.ator ? nome(r.ator) : 'sistema'}</strong> {r.frase ?? r.acao}
      {r.alvo?.texto && <> {r.alvo.link ? <Link para={r.alvo.link}>{r.alvo.texto}</Link> : <em>{r.alvo.texto}</em>}</>}
      {r.complemento && <> ({r.complemento})</>}
      {r.detalhes.campo && <> (campo {r.detalhes.campo})</>}
    </li>
  )
}
