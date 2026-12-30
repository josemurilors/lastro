import { useContext, useState } from 'react'
import { api, type Documento, explicar, type Informacao, type Salvo } from './api'
import { abre, acharCanal, quemVe, requisitos } from './canais'
import { Aviso, Dialogo, hora, Link, nome, quando, Situacao, useDados } from './comum'
import { Conteudo } from './conteudo'
import { App } from './contexto'
import { Diff } from './diff'
import { buscarDiff } from './diffs'
import { Editor, rascunhoDeDocumento } from './editor'
import { rascunhos, sujo } from './rascunhos'

/** Uma informação como mensagem: autor, hora, título e blocos, com as ações. */
export function Item({ info, canalId, editando, editar, salvo, arquivar, inteira }: {
  info: Informacao
  canalId: number
  editando: boolean
  editar: (v: boolean) => void
  salvo: (r: Salvo) => void
  arquivar?: () => void
  inteira?: boolean
}) {
  const [diff, setDiff] = useState(false)
  const [tudo, setTudo] = useState(false)
  const [mover, setMover] = useState(false)
  const [copiado, setCopiado] = useState('')
  const longa = !inteira && info.conteudo.split('\n').length > 20

  return (
    <article className="info" tabIndex={-1} id={`info-${info.id}`} aria-label={info.titulo}>
      <header>
        <b>{nome(info.autor)}</b> <time dateTime={info.criado_em} title={quando(info.criado_em)}>{hora(info.criado_em)}</time>
        {info.numero > 1 && (
          <button type="button" className="ligacao ver-diff" aria-expanded={diff} title={`editado por ${nome(info.editor)} em ${quando(info.atualizado_em)}`} onClick={() => setDiff(!diff)}>
            (editado)
          </button>
        )}
        {!editando && (
          <span className="acoes-info">
            <button type="button" aria-label={`Editar ${info.titulo}`} onClick={() => editar(true)}>Editar</button>
            <Link className="botao" para={`/documentos/${info.id}/historico`} aria-label={`Histórico de ${info.titulo}`}>Histórico</Link>
            <button
              type="button"
              aria-label={`Copiar link de ${info.titulo}`}
              onClick={() =>
                navigator.clipboard.writeText(`${location.origin}/documentos/${info.id}`).then(
                  () => setCopiado('Link copiado'),
                  () => setCopiado('Não deu para copiar'),
                )
              }
            >
              {copiado || 'Copiar link'}
            </button>
            <button type="button" aria-label={`Mover ${info.titulo}`} onClick={() => setMover(true)}>Mover</button>
            {arquivar && <button type="button" aria-label={`Arquivar ${info.titulo}`} onClick={arquivar}>Arquivar</button>}
          </span>
        )}
      </header>
      {diff && (
        <Previa id={info.id} numero={info.numero}>
          editado por {nome(info.editor)} em {quando(info.atualizado_em)}
        </Previa>
      )}
      {editando ? (
        <Edicao id={info.id} canalId={canalId} fechar={() => editar(false)} salvo={(r) => (editar(false), salvo(r))} />
      ) : (
        <>
          <h2><Link para={`/documentos/${info.id}`}>{info.titulo}</Link></h2>
          <div className={longa && !tudo ? 'recolhido' : undefined}>
            <Conteudo texto={info.conteudo} />
          </div>
          {longa && (
            <button type="button" className="ligacao" aria-expanded={tudo} onClick={() => setTudo(!tudo)}>
              {tudo ? 'Recolher' : 'Ver tudo'}
            </button>
          )}
        </>
      )}
      {mover && <Mover id={info.id} de={canalId} fechar={() => setMover(false)} />}
    </article>
  )
}

/** O editor de blocos sobre a versão atual, no lugar da informação. */
export function Edicao({ id, canalId, salvo, fechar }: { id: number; canalId: number; salvo: (r: Salvo) => void; fechar: () => void }) {
  const chave = `doc:${id}`
  const { dados, erro, recarregar } = useDados(async () => {
    const guardado = rascunhos.get(chave)
    // Rascunho sem mudança é descartado: pode estar sobre uma versão velha.
    return guardado && sujo(guardado) ? guardado : (rascunhos.delete(chave), rascunhoDeDocumento(await api<Documento>('GET', `/documentos/${id}`)))
  }, chave)
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  return <Editor chave={chave} inicial={dados} id={id} canalId={canalId} comMotivo salvo={salvo} fechar={fechar} />
}

export function Previa({ id, numero, children }: { id: number; numero: number; children?: React.ReactNode }) {
  const { dados, erro, recarregar } = useDados(() => buscarDiff(id, numero - 1, numero), `${id} ${numero}`)
  return (
    <div className="previa">
      {children && <p className="discreto">{children}</p>}
      {!dados ? <Situacao dados={dados} erro={erro} repetir={recarregar} /> : <Diff blocos={dados} limite={12} />}
      <Link para={`/documentos/${id}/diff?de=${numero - 1}&ate=${numero}`}>Abrir comparação</Link>
    </div>
  )
}

function Mover({ id, de, fechar }: { id: number; de: number; fechar: () => void }) {
  const { categorias, atualizar } = useContext(App)
  const [erro, setErro] = useState<string>()
  return (
    <Dialogo titulo="Mover informação" fechar={fechar}>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          const para = Number(new FormData(e.currentTarget).get('canal'))
          const origem = acharCanal(categorias, de)!
          const destino = acharCanal(categorias, para)!
          const antes = requisitos(origem.grupo.grupo_leitura, origem.canal.grupo_leitura)
          const depois = requisitos(destino.grupo.grupo_leitura, destino.canal.grupo_leitura)
          if (abre(antes, depois) && !confirm(`1 informação passa a ser vista por ${quemVe(depois)}. As senhas continuam só para quem já podia vê-las. Mover mesmo assim?`)) return
          try {
            await api('PUT', `/documentos/${id}/canal`, { canal_id: para })
            atualizar()
            fechar()
          } catch (x) {
            setErro(explicar(x))
          }
        }}
      >
        <label htmlFor="destino">Canal de destino</label>
        <select id="destino" name="canal" required>
          {categorias.map((g) => (
            <optgroup key={g.id} label={g.nome}>
              {g.canais.filter((c) => c.id !== de && !c.arquivado_em).map((c) => <option key={c.id} value={c.id}>{c.nome}</option>)}
            </optgroup>
          ))}
        </select>
        {erro && <Aviso erro>{erro}</Aviso>}
        <div className="acoes">
          <button className="principal">Mover</button>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
