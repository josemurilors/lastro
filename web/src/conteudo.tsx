import { useContext, useMemo, useState } from 'react'
import { analisar, type Bloco } from './blocos'
import { Markdown, Referencias } from './markdown'
import { Revelar } from './segredo'

export function Copiar({ valor, rotulo }: { valor: string; rotulo: string }) {
  const [feito, setFeito] = useState('')
  return (
    <>
      <button
        type="button"
        className="ligacao"
        aria-label={`Copiar ${rotulo}`}
        onClick={() =>
          navigator.clipboard.writeText(valor).then(
            () => setFeito('Copiado'),
            () => setFeito('Não deu para copiar'),
          )
        }
      >
        {feito || 'Copiar'}
      </button>
      <span className="so-leitor" role="status">{feito}</span>
    </>
  )
}

function Guardada({ marcador }: { marcador: string }) {
  const { segredos } = useContext(Referencias)
  const id = marcador.slice(9, -2)
  const rotulo = segredos.find((s) => s.id === id)?.rotulo ?? `segredo ${id}`
  return <Revelar id={id} rotulo={rotulo} />
}

function Um({ b }: { b: Bloco }) {
  if (b.tipo === 'texto') return <Markdown texto={b.texto} />
  if (b.tipo === 'imagem') return <Markdown texto={b.bruto} />
  if (b.tipo === 'codigo')
    return (
      <figure className="codigo">
        <figcaption className="codigo-topo">
          <span>{b.linguagem || 'texto'}</span>
          <Copiar valor={b.codigo} rotulo="código" />
        </figcaption>
        <pre tabIndex={0}><code>{b.codigo}</code></pre>
      </figure>
    )
  if (b.tipo === 'senha')
    return (
      <dl className="campos">
        <dt>{b.nome}</dt>
        <dd className="segredo">{b.marcador ? <Guardada marcador={b.marcador} /> : <span>•••••• ainda não guardada</span>}</dd>
      </dl>
    )
  return (
    <dl className="campos">
      {b.campos.map((c, i) => (
        <div key={i}>
          <dt>{c.nome}</dt>
          <dd>
            <Markdown texto={c.valor} />
            <Copiar valor={c.valor} rotulo={c.nome} />
          </dd>
        </div>
      ))}
    </dl>
  )
}

/** A página em modo de leitura, bloco a bloco. */
export function Conteudo({ texto }: { texto: string }) {
  const blocos = useMemo(() => analisar(texto), [texto])
  return (
    <div className="conteudo">
      {blocos.map((b, i) => <Um key={i} b={b} />)}
    </div>
  )
}
