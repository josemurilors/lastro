import { createContext, memo, type ReactNode, useContext, useState } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import type { Item, Segredo } from './api'
import { Link } from './comum'
import { Revelar } from './segredo'

export const Referencias = createContext<{ catalogoPronto?: boolean; documentos: Item[]; segredos: Segredo[] }>({ documentos: [], segredos: [] })

type No = { type: string; value?: string; url?: string; children?: No[] }
const MARCAS = /\[\[([^\]\n]+)\]\]|\{\{secret:([0-9a-f]{8})\}\}/g

/** Troca `[[alvo]]` e `{{secret:id}}` por ligações, só em texto: código fica literal. */
function marcas() {
  return function visitar(no: No) {
    if (!no.children || no.type === 'link') return
    no.children = no.children.flatMap((filho) => {
      if (filho.type !== 'text') {
        visitar(filho)
        return [filho]
      }
      const texto = filho.value!
      // Quebra de linha simples é mantida.
      const quebrar = (t: string): No[] => t.split('\n').flatMap((v, i) => (i ? [{ type: 'break' }, { type: 'text', value: v }] : [{ type: 'text', value: v }]))
      const partes: No[] = []
      let fim = 0
      for (const m of texto.matchAll(MARCAS)) {
        partes.push(...quebrar(texto.slice(fim, m.index)))
        const [alvo, apelido] = (m[1] ?? '').split('|')
        const url = m[2] ? `#segredo:${m[2]}` : `#wiki:${encodeURIComponent(alvo.split('#')[0].trim())}`
        partes.push({ type: 'link', url, children: [{ type: 'text', value: m[2] ?? (apelido?.trim() || alvo.trim()) }] })
        fim = m.index + m[0].length
      }
      partes.push(...quebrar(texto.slice(fim)))
      return partes
    })
  }
}

/** Anexos só em imagens. Só `http`, `https`, `mailto` e âncora na própria página; o resto perde o endereço. */
const endereco = (url: string, chave: string) =>
  chave === 'src' && /^anexo:[a-f0-9]{32}$/.test(url) ? url : (/^(https?:|mailto:|#)/i.test(url) ? url : '')

function Ligacao({ href, children }: { href?: string; children?: ReactNode }) {
  const { documentos, segredos, catalogoPronto } = useContext(Referencias)
  if (href?.startsWith('#segredo:')) {
    const id = href.slice(9)
    const rotulo = segredos.find((s) => s.id === id)?.rotulo ?? `segredo ${id}`
    return (
      <span className="segredo">
        {rotulo} <Revelar id={id} rotulo={rotulo} />
      </span>
    )
  }
  if (href?.startsWith('#wiki:')) {
    const alvo = decodeURIComponent(href.slice(6))
    if (!catalogoPronto) return <span>{children}</span>
    const destino = documentos.find((d) => d.titulo.toLowerCase() === alvo.toLowerCase())
    return destino ? (
      <Link para={`/documentos/${destino.id}`}>{children}</Link>
    ) : (
      <Link para={`/novo?titulo=${encodeURIComponent(alvo)}`} className="inexistente" title={`Criar "${alvo}"`}>
        {children} (criar)
      </Link>
    )
  }
  return href ? (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  ) : (
    <span>{children}</span>
  )
}

function Anexo({ id, alt }: { id: string; alt?: string }) {
  const [falhou, falhar] = useState(false)
  return falhou ? <span>imagem indisponível</span> : (
    <img src={`/api/anexos/${id}`} alt={alt || 'imagem'} style={{ maxWidth: '100%' }} onError={() => falhar(true)} />
  )
}

function Secao({ nivel: H, children }: { nivel: 'h2' | 'h3'; children?: ReactNode }) {
  return (
    <H>
      <a>{children}</a>
    </H>
  )
}

const componentes: Components = {
  a: ({ href, children }) => <Ligacao href={href}>{children}</Ligacao>,
  // Imagem externa avisaria terceiros que o documento foi aberto: vira ligação.
  img: ({ src, alt }) => typeof src === 'string' && src.startsWith('anexo:')
    ? <Anexo key={src} id={src.slice(6)} alt={alt} />
    : <Ligacao href={typeof src === 'string' ? src : undefined}>imagem: {alt || 'sem descrição'}</Ligacao>,
  // O h1 é o título da página; `#` e `##` viram h2.
  h1: ({ children }) => <Secao nivel="h2">{children}</Secao>,
  h2: ({ children }) => <Secao nivel="h2">{children}</Secao>,
  h3: ({ children }) => <Secao nivel="h3">{children}</Secao>,
}

/** Markdown sem HTML cru: o react-markdown mostra HTML como texto. */
export const Markdown = memo(function Markdown({ texto }: { texto: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown remarkPlugins={[marcas]} urlTransform={endereco} components={componentes}>
        {texto}
      </ReactMarkdown>
    </div>
  )
})
