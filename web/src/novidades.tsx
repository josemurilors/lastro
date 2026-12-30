import { Fragment, useContext, useEffect, useState } from 'react'
import { api, ErroApi, type Evento } from './api'
import { acharCanal, enderecoDo } from './canais'
import { Contagem, dia, Etiqueta, Link, nome, Situacao } from './comum'
import { App } from './contexto'
import { Previa } from './informacao'

const ACOES: Record<string, string> = {
  'documento.criado': 'criou',
  'documento.editado': 'editou',
  'documento.restaurado': 'restaurou',
  'segredo.criado': 'guardou a senha',
  'segredo.trocado': 'trocou a senha',
}

type Pagina = { itens: Evento[]; proximo: number | null }

/** Feed geral: do mais novo para o mais antigo, só dos canais que a pessoa vê. */
export function Novidades() {
  const { versao } = useContext(App)
  const [eventos, setEventos] = useState(new Map<number, Evento>())
  const [proximo, setProximo] = useState<number | null>()
  const [erro, setErro] = useState<ErroApi>()

  async function buscar(antes?: number) {
    try {
      const p = await api<Pagina>('GET', antes ? `/feed?antes=${antes}` : '/feed')
      setEventos((m) => new Map([...m, ...p.itens.map((e) => [e.seq, e] as const)]))
      // A atualização periódica não pode voltar o ponto de onde "Mais antigas" continua.
      setProximo((atual) => (antes || atual === undefined ? p.proximo : atual))
      setErro(undefined)
    } catch (e) {
      setErro(e as ErroApi)
    }
  }

  useEffect(() => {
    void buscar()
    const relogio = setInterval(() => document.visibilityState === 'visible' && void buscar(), 10_000)
    return () => clearInterval(relogio)
  }, [versao])

  const lista = [...eventos.values()].sort((a, b) => b.seq - a.seq)
  return (
    <>
      <h1>Novidades</h1>
      {(proximo === undefined || erro) && <Situacao dados={proximo === undefined ? undefined : eventos} erro={erro} repetir={() => void buscar()} />}
      {proximo !== undefined && !lista.length && <p className="discreto">Nada ainda.</p>}
      {lista.map((e, i) => (
        <Fragment key={e.seq}>
          {(i === 0 || dia(lista[i - 1].quando) !== dia(e.quando)) && <h3 className="dia">{dia(e.quando)}</h3>}
          <Novidade e={e} />
        </Fragment>
      ))}
      {proximo != null && <div className="acoes"><button type="button" onClick={() => void buscar(proximo)}>Mais antigas</button></div>}
    </>
  )
}

function Novidade({ e }: { e: Evento }) {
  const { categorias } = useContext(App)
  const [expandido, setExpandido] = useState(false)
  const doc = e.documento_id !== undefined && e.numero !== undefined
  const { canal, grupo } = acharCanal(categorias, e.canal_id) ?? {}
  return (
    <article className="novidade" tabIndex={-1} aria-label={`${e.autor ? nome(e.autor) : 'sistema'} ${ACOES[e.acao]} ${e.titulo ?? e.rotulo ?? ''}`}>
      {e.autor && <Etiqueta numero={e.numero} autor={e.autor} em={e.quando} />}
      <p>
        {e.autor ? nome(e.autor) : 'Sistema'} {ACOES[e.acao]}{' '}
        {doc ? <Link para={`/documentos/${e.documento_id}`}>{e.titulo}</Link> : <Link para="/segredos">{e.rotulo}</Link>}
        {canal && <> em <Link para={enderecoDo(canal)}>#{canal.nome}{grupo?.espaco === 'ia' && ' (IA)'}</Link></>}
      </p>
      {e.resumo && <p className="discreto">{e.resumo}</p>}
      {doc && (
        <>
          <p>
            <Contagem mais={e.linhas_mais} menos={e.linhas_menos} />{' '}
            <button type="button" className="ligacao ver-diff" aria-expanded={expandido} onClick={() => setExpandido(!expandido)}>
              {expandido ? 'Fechar diff' : 'Ver diff'}
            </button>
          </p>
          {expandido && <Previa id={e.documento_id!} numero={e.numero!} />}
        </>
      )}
    </article>
  )
}
