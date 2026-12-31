import { type AnchorHTMLAttributes, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode, useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { type Autor, demora, ErroApi, explicar } from './api'
import { ir } from './rota'

/** Ligação interna: navega sem recarregar, e Ctrl+clique continua abrindo outra aba. */
export function Link({ para, children, ...resto }: { para: string } & AnchorHTMLAttributes<HTMLAnchorElement>) {
  return (
    <a
      {...resto}
      href={para}
      onClick={(e) => {
        resto.onClick?.(e)
        if (e.defaultPrevented || e.button || e.ctrlKey || e.metaKey || e.shiftKey) return
        e.preventDefault()
        ir(para)
      }}
    >
      {children}
    </a>
  )
}

export const nome = (a: Autor) => `${a.nome}${a.ia ? ' · IA' : ''}${a.ativo ? '' : ' (desativado)'}`
export const hora = (q: string) => new Date(q).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' })
export const dia = (q: string) => new Date(q).toLocaleDateString('pt-BR', { weekday: 'short', day: '2-digit', month: '2-digit', year: 'numeric' })
export const quando = (q: string) => new Date(q).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' })

const RELATIVO = new Intl.RelativeTimeFormat('pt-BR', { numeric: 'auto' })
const UNIDADES = [['year', 31536e6], ['month', 2592e6], ['week', 6048e5], ['day', 864e5], ['hour', 36e5], ['minute', 6e4]] as const

/** "há 2 dias", com a data exata ao focar, ao passar o mouse e na impressão. */
export function Relativo({ em }: { em: string }) {
  const passou = Date.now() - new Date(em).getTime()
  const [unidade, ms] = UNIDADES.find(([, ms]) => passou >= ms) ?? UNIDADES[5]
  return (
    <time className="com-dica" tabIndex={0} dateTime={em} title={quando(em)}>
      {passou < 6e4 ? 'agora' : RELATIVO.format(-Math.floor(passou / ms), unidade)}
    </time>
  )
}

/** A assinatura do produto: `r14 · mferreira · 14:32`. */
export function Etiqueta({ numero, autor, em }: { numero?: number; autor: Autor; em: string }) {
  return (
    <span className="etiqueta" title={`${nome(autor)}, ${quando(em)}`}>
      {numero !== undefined && `r${numero} · `}
      {autor.login}
      {autor.ia && ' · IA'}
      {!autor.ativo && ' (desativado)'} · {hora(em)}
    </span>
  )
}

export function Contagem({ mais, menos }: { mais?: number; menos?: number }) {
  return (
    <span>
      <span className="mais">+{mais ?? 0}</span> <span className="menos">−{menos ?? 0}</span>
    </span>
  )
}

export function Aviso({ erro, children }: { erro?: boolean; children: ReactNode }) {
  return (
    <div className={erro ? 'aviso erro' : 'aviso'} role={erro ? 'alert' : 'status'}>
      {children}
    </div>
  )
}

/** Carrega algo da API e recarrega quando `chave` muda. */
export function useDados<T>(buscar: () => Promise<T>, chave: string) {
  const [estado, setEstado] = useState<{ chave: string; dados?: T; erro?: ErroApi }>({ chave })
  const [vez, setVez] = useState(0)
  const ref = useRef(buscar)
  ref.current = buscar
  useEffect(() => {
    let vivo = true
    ref.current().then(
      (dados) => vivo && setEstado({ chave, dados }),
      (erro) => vivo && setEstado((a) => ({ chave, dados: a.chave === chave ? a.dados : undefined, erro })),
    )
    return () => void (vivo = false)
  }, [chave, vez])
  const recarregar = useCallback(() => setVez((v) => v + 1), [])
  const meu = estado.chave === chave ? estado : { chave }
  return { dados: (meu as typeof estado).dados, erro: (meu as typeof estado).erro, recarregar }
}

/** Estados de carregando e erro. Devolve `null` quando já há dados para mostrar. */
export function Situacao({ dados, erro, repetir }: { dados: unknown; erro?: ErroApi; repetir: () => void }) {
  if (erro)
    return (
      <Aviso erro>
        {explicar(erro)}{' '}
        <button type="button" onClick={repetir}>
          Tentar de novo
        </button>
      </Aviso>
    )
  return dados === undefined ? <p className="discreto" role="status">Carregando…</p> : null
}

/** `<dialog>` modal: o navegador prende o foco, fecha com Esc e devolve o foco a quem abriu. */
export function Dialogo({ titulo, fechar, children }: { titulo: string; fechar: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const origem = document.activeElement as HTMLElement | null
    ref.current?.showModal()
    return () => origem?.focus()
  }, [])
  return (
    // O React propaga `close` de um diálogo de dentro: só o próprio fecha este.
    <dialog ref={ref} aria-label={titulo} onClose={(e) => e.target === e.currentTarget && fechar()}>
      <h2>{titulo}</h2>
      {children}
      <Lentos />
    </dialog>
  )
}

/** Confere em outra aba se a gravação chegou, sem perder o texto desta. */
export function Conferir() {
  return (
    <a className="botao" href={location.pathname === '/novo' ? '/' : location.pathname.replace(/\/editar$/, '')} target="_blank" rel="noopener">
      Conferir em outra aba
    </a>
  )
}

export function Falha({ erro }: { erro: unknown }) {
  return (
    <Aviso erro>
      {explicar(erro)} {erro instanceof ErroApi && erro.incerto && <Conferir />}
    </Aviso>
  )
}

/** Aviso de demora. Vai na raiz e dentro de cada diálogo, porque fora do diálogo modal nada se clica. */
export function Lentos() {
  const v = useSyncExternalStore(demora.assinar, demora.ver)
  if (v === '00') return null
  return (
    <div className="lentos">
      {v[0] === '1' && (
        <Aviso>
          O servidor está demorando a responder. <button type="button" onClick={demora.cancelar}>Cancelar o pedido</button>
        </Aviso>
      )}
      {v[1] === '1' && (
        <Aviso>
          Sem resposta há mais de 10 segundos. Pode já ter sido salvo: não envie de novo sem conferir. <Conferir />
        </Aviso>
      )}
    </div>
  )
}

/** Botão de ação demorada: diz o que está fazendo e não aceita outro clique. */
export function Envio({ ocupado, fazendo, children, disabled, ...resto }: { ocupado: boolean; fazendo: string } & ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button {...resto} disabled={ocupado || disabled} aria-busy={ocupado}>
      {ocupado ? fazendo : children}
    </button>
  )
}

/** Devolve o que há de errado no valor, ou nada. Nunca repete o valor. */
export type Regra = (valor: string, campo: HTMLInputElement) => string | undefined

export const obrigatorio = (falta: string, max: number): Regra => (v) =>
  !v.trim() ? falta : new TextEncoder().encode(v).length > max ? `Texto longo demais: até ${max} caracteres.` : undefined

/** Erros dos campos de um formulário, por `name`. O servidor continua validando. */
export function useCampos(regras: Record<string, Regra>) {
  const [erros, setErros] = useState<Record<string, string | undefined>>({})
  // As regras só leem `value`, que o `select` também tem.
  const ver = (e: HTMLInputElement | HTMLSelectElement) => regras[e.name]?.(e.value, e as HTMLInputElement)
  return {
    erros,
    setErros,
    sair: (e: HTMLInputElement | HTMLSelectElement) => {
      const achado = ver(e)
      setErros((a) => ({ ...a, [e.name]: achado }))
    },
    /** Confere tudo antes de enviar e leva o foco ao primeiro campo errado. */
    conferir: (form: HTMLFormElement) => {
      const campos = [...form.querySelectorAll<HTMLInputElement>('input[name], select[name]')].filter((e) => regras[e.name])
      const achados = Object.fromEntries(campos.map((e) => [e.name, ver(e)]))
      setErros(achados)
      const primeiro = campos.find((e) => achados[e.name])
      primeiro?.focus()
      return !primeiro
    },
  }
}

export function Campo({ campos, rotulo, dica, ...input }: { campos: ReturnType<typeof useCampos>; rotulo: string; dica?: string; id: string; name: string } & InputHTMLAttributes<HTMLInputElement>) {
  const erro = campos.erros[input.name]
  return (
    <>
      <label htmlFor={input.id}>{rotulo}</label>
      <input {...input} aria-invalid={!!erro} aria-describedby={`${input.id}-nota`} onBlur={(e) => campos.sair(e.currentTarget)} />
      <p id={`${input.id}-nota`} className={erro ? 'nota-campo erro' : 'nota-campo'} aria-live="polite">
        {erro ?? dica}
      </p>
    </>
  )
}
