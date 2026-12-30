import { useContext, useEffect, useState } from 'react'
import { api, type Documento, ErroApi, explicar, type Revisao } from './api'
import { Aviso, Contagem, Conferir, dia, Dialogo, Envio, Etiqueta, Link, nome, Situacao, useDados } from './comum'
import { Conteudo } from './conteudo'
import { App } from './contexto'
import { Diff } from './diff'
import { buscarDiff } from './diffs'
import { Edicao } from './informacao'
import { rascunhos, sujo } from './rascunhos'
import { guardar, ir } from './rota'

function Cabecalho({ id, titulo }: { id: string; titulo: string }) {
  return (
    <>
      <h2>{titulo}</h2>
      <nav aria-label="Deste documento" className="acoes">
        <Link className="botao" para={`/documentos/${id}`}>Ler</Link>
        <Link className="botao" para={`/documentos/${id}/editar`}>Editar</Link>
        <Link className="botao" para={`/documentos/${id}/historico`}>Histórico</Link>
      </nav>
    </>
  )
}

/** Painel direito: uma informação para ler ou editar. `canal` avisa o centro de onde ela mora. */
export function Ler({ id, editar, canal }: { id: string; editar: boolean; canal: (id: number) => void }) {
  const { versao } = useContext(App)
  const { dados: d, erro, recarregar } = useDados(() => api<Documento>('GET', `/documentos/${id}`), `${id} ${versao}`)
  useEffect(() => {
    if (!d) return
    document.title = `${d.titulo} · Lastro`
    canal(d.canal_id)
  }, [d])

  useEffect(() => {
    if (!editar) return
    guardar(() => {
      const r = rascunhos.get(`doc:${id}`)
      return !r || !sujo(r) || confirm('Há texto não salvo. Sair mesmo assim? O rascunho fica guardado nesta aba.')
    })
    return () => guardar(null)
  }, [editar, id])

  if (!d) return <Situacao dados={d} erro={erro} repetir={recarregar} />
  return (
    <article>
      <Cabecalho id={id} titulo={d.titulo} />
      {editar ? (
        <Edicao
          id={d.id}
          canalId={d.canal_id}
          salvo={() => (guardar(null), ir(`/documentos/${id}`))}
          fechar={() => ir(`/documentos/${id}`)}
        />
      ) : (
        <>
          <p className="cabecalho">
            <Etiqueta numero={d.numero} autor={d.autor} em={d.criada_em} />
            <span className="discreto">
              {nome(d.autor)} em {dia(d.criada_em)}
              {d.arquivado_em && ' · arquivado'}
              {d.estado_revisao === 'nao_revisado' && ' · não revisado'}
            </span>
          </p>
          {erro && <Situacao dados={d} erro={erro} repetir={recarregar} />}
          <Conteudo texto={d.conteudo} />
        </>
      )}
    </article>
  )
}

export function Historico({ id }: { id: string }) {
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
      <Cabecalho id={id} titulo={atual.titulo} />
      <h3>Histórico</h3>
      <div className="rolagem">
        <table className="tabela">
          <thead>
            <tr><th>De</th><th>Até</th><th>Revisão</th><th>Mudança</th><th><span className="so-leitor">Ações</span></th></tr>
          </thead>
          <tbody>
            {dados.itens.map((r) => (
              <tr key={r.numero}>
                <td><input type="radio" name="de" aria-label={`comparar de r${r.numero}`} checked={de === r.numero} onChange={() => setEscolha({ de: r.numero, ate })} /></td>
                <td><input type="radio" name="ate" aria-label={`comparar até r${r.numero}`} checked={ate === r.numero} onChange={() => setEscolha({ de, ate: r.numero })} /></td>
                <td>
                  <Etiqueta numero={r.numero} autor={r.autor} em={r.criada_em} />
                  <div className="discreto">{dia(r.criada_em)}</div>
                </td>
                <td>
                  <Contagem mais={r.linhas_mais} menos={r.linhas_menos} />
                  <div>{r.restaurada_de ? `restaurou r${r.restaurada_de}. ` : ''}{r.resumo}</div>
                </td>
                <td>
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
        <button type="button" className="principal" onClick={() => ir(`/documentos/${id}/diff?de=${de}&ate=${ate}`)}>
          Comparar r{de} com r{ate}
        </button>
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

export function Comparar({ id, de, ate }: { id: string; de: number; ate: number }) {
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
      <h1>{itens[0].titulo}</h1>
      <p><Link para={`/documentos/${id}`}>Voltar à informação</Link></p>
      <p className="cabecalho">
        {antes ? <Etiqueta numero={antes.numero} autor={antes.autor} em={antes.criada_em} /> : <span className="etiqueta">vazio</span>}
        <span aria-label="para">→</span>
        {depois && <Etiqueta numero={depois.numero} autor={depois.autor} em={depois.criada_em} />}
      </p>
      {antes && depois && antes.titulo !== depois.titulo && (
        <p>Título: <del>{antes.titulo}</del> → <ins>{depois.titulo}</ins></p>
      )}
      <Diff blocos={blocos} />
    </>
  )
}
