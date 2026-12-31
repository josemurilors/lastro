import { useContext, useEffect, useState } from 'react'
import { api, ErroApi, type Evento, type Item } from './api'
import { acharCanal, enderecoDo } from './canais'
import { Contagem, Link, nome, Relativo, Situacao } from './comum'
import { App } from './contexto'
import { Referencias } from './markdown'
import { ler, Tela } from './tela'

const ACOES: Record<string, string> = {
  'documento.criado': 'criou',
  'documento.editado': 'editou',
  'documento.restaurado': 'restaurou',
  'segredo.criado': 'guardou a senha',
  'segredo.trocado': 'trocou a senha',
}

type Pagina = { itens: Evento[]; proximo: number | null }

/** Últimas alterações, páginas da IA por revisar e o que a pessoa abriu há pouco. */
export function Inicio() {
  const { versao, eu } = useContext(App)
  const { documentos } = useContext(Referencias)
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
    document.title = 'Início · Lastro'
    void buscar()
    const relogio = setInterval(() => document.visibilityState === 'visible' && void buscar(), 10_000)
    return () => clearInterval(relogio)
  }, [versao])

  const lista = [...eventos.values()].sort((a, b) => b.seq - a.seq)
  const porRevisar = eu.poderes.includes('espaco_ia') ? documentos.filter((d) => d.espaco === 'ia' && !d.arquivado_em) : []
  const abertas = ler<number[]>(`abertas.${eu.login}`, []).flatMap((id) => documentos.find((d) => d.id === id) ?? [])

  return (
    <Tela>
      <header className="cabecalho">
        <h1>Início</h1>
      </header>
      <div className="miolo outras">
        <h2 id="ultimas">Últimas alterações</h2>
        {(proximo === undefined || erro) && <Situacao dados={proximo === undefined ? undefined : eventos} erro={erro} repetir={() => void buscar()} />}
        {proximo !== undefined && !lista.length && <p className="vazio">Nada ainda. Abra um canal e crie a primeira página.</p>}
        {!!lista.length && (
          <table className="tabela linhas empilha" aria-labelledby="ultimas">
            <thead>
              <tr>
                <th scope="col">Quem</th>
                <th scope="col">O quê</th>
                <th scope="col">Onde</th>
                <th scope="col">Mudança</th>
                <th scope="col">Quando</th>
              </tr>
            </thead>
            <tbody>
              {lista.map((e) => <Linha key={e.seq} e={e} />)}
            </tbody>
          </table>
        )}
        {proximo != null && <div className="acoes"><button type="button" onClick={() => void buscar(proximo)}>Mais antigas</button></div>}
        {!!porRevisar.length && <Lista titulo="IA: não revisadas" itens={porRevisar} />}
        {!!abertas.length && <Lista titulo="Abertas há pouco" itens={abertas} />}
      </div>
    </Tela>
  )
}

function Lista({ titulo, itens }: { titulo: string; itens: Item[] }) {
  const { categorias } = useContext(App)
  return (
    <section aria-label={titulo}>
      <h2>{titulo}</h2>
      <table className="tabela linhas empilha curta">
        <thead className="so-leitor">
          <tr><th scope="col">Página</th><th scope="col">Canal</th><th scope="col">Alterada</th></tr>
        </thead>
        <tbody>
          {itens.map((d) => (
            <tr key={d.id}>
              <td><Link className="titulo-linha" data-linha para={`/documentos/${d.id}`}>{d.titulo}</Link></td>
              <td>{acharCanal(categorias, d.canal_id)?.canal.nome}</td>
              <td className="quando"><Relativo em={d.atualizado_em} /></td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  )
}

function Linha({ e }: { e: Evento }) {
  const { categorias } = useContext(App)
  const doc = e.documento_id !== undefined && e.numero !== undefined
  const { canal, grupo } = acharCanal(categorias, e.canal_id) ?? {}
  return (
    <tr>
      <td>{e.autor ? nome(e.autor) : 'Sistema'}</td>
      <td>
        {ACOES[e.acao]}{' '}
        {doc ? (
          <Link className="titulo-linha" data-linha para={`/documentos/${e.documento_id}`}>{e.titulo}</Link>
        ) : (
          <Link className="titulo-linha" data-linha para="/segredos">{e.rotulo}</Link>
        )}
        {e.resumo && <div className="discreto">{e.resumo}</div>}
      </td>
      <td>{canal && <Link para={enderecoDo(canal)}>{canal.nome}{grupo?.espaco === 'ia' && ' (IA)'}</Link>}</td>
      <td>
        {doc && (
          <Link para={`/documentos/${e.documento_id}/diff?de=${e.numero! - 1}&ate=${e.numero}`} aria-label={`Comparar r${e.numero} de ${e.titulo}`}>
            <Contagem mais={e.linhas_mais} menos={e.linhas_menos} />
          </Link>
        )}
      </td>
      <td className="quando"><Relativo em={e.quando} /></td>
    </tr>
  )
}
