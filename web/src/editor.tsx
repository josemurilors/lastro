import { useContext, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { EquipeDaSenha, FALTA_EQUIPE, type Quem } from './equipe-senha'
import { api, ErroApi, explicar, type Documento, type Salvo } from './api'
import { analisar, type Bloco, deFicha, esconder, mudar, pareceFicha, serializar, suspeitas, vaoParaOCofre } from './blocos'
import { acharCanal } from './canais'
import { TIPOS } from './canal'
import { Aviso, Campo, Conferir, Envio, Link, nome, useCampos } from './comum'
import { Anexo } from './anexo'
import { App } from './contexto'
import { comparar, Diff } from './diff'
import { aceita, faltam, RECUSA } from './envios'
import { assinarEnvios, assinatura, avisarEnvios, type BlocoEd, emEnvio, falhas, imagens, type Rascunho, rascunhos, semEnvio, sujo } from './rascunhos'

let proximo = 1
const comChave = (b: Bloco): BlocoEd => ({ ...b, k: proximo++ })
/** Tipos que se escolhem vazios; a imagem nasce de um arquivo. */
type TipoEscrito = Exclude<Bloco['tipo'], 'imagem'>
const VAZIOS: Record<TipoEscrito, () => Bloco> = {
  texto: () => ({ tipo: 'texto', texto: '', bruto: '' }),
  campos: () => ({ tipo: 'campos', campos: [{ nome: '', valor: '' }], bruto: '' }),
  senha: () => ({ tipo: 'senha', nome: 'Senha', valor: '', marcador: '', bruto: '' }),
  codigo: () => ({ tipo: 'codigo', linguagem: '', codigo: '', bruto: '' }),
}
const NOMES: Record<Bloco['tipo'], string> = { texto: 'Texto', campos: 'Campos', senha: 'Senha', codigo: 'Código', imagem: 'Imagem' }
const ESCRITOS = Object.keys(VAZIOS) as TipoEscrito[]

/** Rascunho de partida, de um texto já salvo ou em branco. */
export function rascunhoDe(titulo: string, conteudo: string, base: number): Rascunho {
  const blocos = (conteudo ? analisar(conteudo) : [VAZIOS.texto()]).map(comChave)
  return { tipo: 'registro', titulo, blocos, resumo: '', base, grupo: '', original: assinatura(titulo, blocos, ''), cauda: /\n*$/.exec(conteudo)![0] }
}

// Só a quebra final não é diferença que interesse a quem resolve o conflito.
const semQuebraFinal = (t: string) => t.replace(/\n+$/, '')
const mascarar = (t: string) => t.replace(/\|\|[^\n]*?\|\|/g, '||••••||')

/** Mostra, antes de publicar, o que o servidor vai tirar do texto e guardar no cofre. */
export function VaoParaOCofre({ texto }: { texto: string }) {
  const achados = vaoParaOCofre(texto)
  if (achados === null) return <Aviso erro>Há || sem par numa linha: o salvamento será recusado. Feche as barras ou use um bloco de Código.</Aviso>
  if (!achados.length) return null
  return (
    <Aviso>
      Ao publicar ou salvar, vai para o cofre como senha:{' '}
      {achados.map((a, i) => (
        <span key={i}>
          {i > 0 && ', '}
          <code>{a.valor}</code>
          {a.nome && ` (${a.nome})`}
        </span>
      ))}
      . Se não for senha, ponha o trecho num bloco de Código.
    </Aviso>
  )
}

/** Campo pedido quando o canal é aberto e há senha nova: quem poderá mostrá-la. */
export function QuemVeASenha({ valor, mudar, id }: { valor: Quem; mudar: (v: Quem) => void; id: string }) {
  const campos = useCampos({ grupo_segredo: FALTA_EQUIPE })
  return <EquipeDaSenha campos={campos} rotulo="Quem pode ver a senha (equipe)" id={id} name="grupo_segredo" valor={valor} mudar={mudar} />
}

export function Editor({ chave, inicial, id, canalId, salvo, fechar }: {
  chave: string
  inicial: Rascunho
  id?: number
  canalId: number
  salvo: (r: Salvo) => void
  /** `descartar` falso: fecha guardando o rascunho (Esc). */
  fechar: (descartar: boolean) => void
}) {
  const { categorias, atualizar, ad } = useContext(App)
  const [r, setR] = useState(() => rascunhos.get(chave) ?? inicial)
  const [markdown, setMarkdown] = useState<string>()
  // Fora do componente: trocar de canal não pode destravar nem esquecer um envio no ar.
  const falha = useSyncExternalStore(assinarEnvios, () => falhas.get(chave))
  const enviando = useSyncExternalStore(assinarEnvios, () => emEnvio.has(chave))
  const setFalha = (f?: ErroApi) => {
    if (f) falhas.set(chave, f)
    else falhas.delete(chave)
    avisarEnvios()
  }
  /** Este editor é o que enviou: ele mesmo fecha pelo `salvo`. */
  const enviou = useRef(false)
  const montado = useRef(true)
  useEffect(() => ((montado.current = true), () => void (montado.current = false)), [])
  const estavaEnviando = useRef(enviando)
  useEffect(() => {
    // Editor reaberto durante o envio: se deu certo, o rascunho sumiu e não há o que editar.
    if (estavaEnviando.current && !enviando && !enviou.current && !rascunhos.has(chave)) fechar(true)
    estavaEnviando.current = enviando
  }, [enviando])
  const [ignoradas, setIgnoradas] = useState<string[]>([])
  const [avisar, setAvisar] = useState(false)
  const [removido, setRemovido] = useState<{ b: BlocoEd; i: number }>()
  const [menu, setMenu] = useState<number>()
  const [focar, setFocar] = useState<number>()
  const form = useRef<HTMLFormElement>(null)
  const arquivos = useRef<HTMLInputElement>(null)
  const [recusa, setRecusa] = useState(false)
  const [, redesenhar] = useState(0)
  // O envio termina fora deste componente e grava no rascunho guardado.
  useEffect(() => assinarEnvios(() => {
    const novo = rascunhos.get(chave)
    if (novo) setR(novo)
    redesenhar((n) => n + 1)
  }), [chave])

  const conteudo = markdown ?? serializar(r.blocos)
  const achado = acharCanal(categorias, canalId)
  const semPerguntar = achado?.grupo.espaco === 'ia' && ad
  const soTexto = markdown ?? r.blocos.filter((b) => b.tipo !== 'codigo' && b.tipo !== 'senha').map((b) => b.bruto).join('\n')
  const pendentes = r.blocos.filter(semEnvio)
  const paradas = pendentes.filter((b) => imagens.ver(b.k)?.falha).length
  const espera = faltam(pendentes.length - paradas, paradas)
  const temSenhaNova = r.blocos.some((b) => b.tipo === 'senha' && b.valor) || !!vaoParaOCofre(soTexto)?.length
  const pedeGrupo = (temSenhaNova && !semPerguntar) || falha?.corpo.campo === 'grupo_segredo'
  const linhas = conteudo.split('\n')
  const claras = suspeitas(conteudo).filter((n) => !ignoradas.includes(linhas[n]))
  const conflito = falha?.status === 409 ? falha.corpo.atual : undefined

  function guardar(novo: Rascunho) {
    rascunhos.set(chave, novo)
    setR(novo)
  }
  const blocos = (lista: BlocoEd[]) => guardar({ ...r, blocos: lista })
  const trocar = (i: number, b: BlocoEd) => blocos(r.blocos.map((x, j) => (j === i ? b : x)))

  useEffect(() => {
    if (focar === undefined) return
    form.current?.querySelector<HTMLElement>(`[data-bloco="${focar}"] :is(textarea, input)`)?.focus()
    setFocar(undefined)
  }, [focar, r.blocos])

  function inserir(i: number, ...novos: Bloco[]) {
    const lista = [...r.blocos]
    const chaveados = novos.map(comChave)
    lista.splice(i, 0, ...chaveados)
    blocos(lista)
    setFocar(chaveados[0].k)
  }
  function tipar(i: number, tipo: TipoEscrito) {
    const b = comChave(VAZIOS[tipo]())
    trocar(i, b)
    setMenu(undefined)
    setFocar(b.k)
  }
  function mover(i: number, passo: -1 | 1) {
    const lista = [...r.blocos]
    const j = i + passo
    if (j < 0 || j >= lista.length) return
    ;[lista[i], lista[j]] = [lista[j], lista[i]]
    blocos(lista)
  }
  /** Um bloco por imagem, depois do bloco `k` (ou no fim); bloco de Texto vazio dá o lugar. */
  function acrescentarImagens(lista: File[], k?: number) {
    const boas = lista.filter(aceita)
    setRecusa(boas.length < lista.length)
    if (!boas.length) return
    const novos = boas.map(() => comChave({ tipo: 'imagem', id: '', alt: '', bruto: '' }))
    const todos = [...r.blocos]
    const onde = todos.findIndex((b) => b.k === k)
    const alvo = todos[onde]
    const vazio = alvo?.tipo === 'texto' && !alvo.texto
    todos.splice(onde < 0 ? todos.length : vazio ? onde : onde + 1, vazio ? 1 : 0, ...novos)
    setMarkdown(undefined)
    blocos(todos)
    setFocar(novos[0].k)
    novos.forEach((b, n) =>
      imagens.enviar(b.k, boas[n], (id) => {
        // O rascunho de agora, não o de quando o envio começou: a descrição já pode ter sido escrita.
        const atual = rascunhos.get(chave)
        if (atual) rascunhos.set(chave, { ...atual, blocos: atual.blocos.map((x) => (x.k === b.k && x.tipo === 'imagem' ? { ...mudar(x, { id }), k: x.k } : x)) })
      }),
    )
  }
  const blocoDe = (alvo: EventTarget) => {
    const k = (alvo as HTMLElement).closest<HTMLElement>('[data-bloco]')?.dataset.bloco
    return k ? Number(k) : undefined
  }
  function remover(i: number) {
    imagens.cancelar(r.blocos[i].k)
    setRemovido({ b: r.blocos[i], i })
    blocos(r.blocos.filter((_, j) => j !== i))
  }

  async function salvar() {
    if (emEnvio.has(chave) || pendentes.length) return
    if (claras.length) return setAvisar(true)
    const foco = document.activeElement as HTMLElement | null
    enviou.current = true
    emEnvio.add(chave)
    setFalha(undefined)
    const corpo = { titulo: r.titulo.trim(), conteudo: conteudo.replace(/\n*$/, r.cauda), // salvar sem mexer não muda um caractere
      resumo: r.resumo, grupo_segredo: r.grupo || null }
    try {
      const resposta = id
        ? await api<Salvo>('POST', `/documentos/${id}/revisoes`, { ...corpo, base_numero: r.base })
        : await api<Salvo>('POST', '/documentos', { ...corpo, tipo: r.tipo, canal_id: canalId })
      rascunhos.delete(chave)
      atualizar()
      // Quem saiu da tela durante o envio não é puxado de volta.
      if (montado.current) salvo(resposta)
    } catch (x) {
      setFalha(x instanceof ErroApi ? x : new ErroApi(0, { erro: 'algo falhou' }))
      enviou.current = false
      // Os campos destravam no próximo desenho; só então o foco volta.
      requestAnimationFrame(() => foco?.focus())
    } finally {
      emEnvio.delete(chave)
      avisarEnvios()
    }
  }

  return (
    <form
      ref={form}
      className="editor"
      aria-label={id ? `Editar ${inicial.titulo}` : 'Nova página'}
      onSubmit={(e) => {
        e.preventDefault()
        void salvar()
      }}
      onPaste={(e) => {
        const colados = [...e.clipboardData.files]
        // Planilha e editor de texto põem texto e imagem juntos: vale o texto.
        if (enviando || !colados.length || e.clipboardData.getData('text/plain')) return
        e.preventDefault()
        acrescentarImagens(colados, blocoDe(e.target))
      }}
      onDragOver={(e) => e.dataTransfer.types.includes('Files') && e.preventDefault()}
      onDrop={(e) => {
        if (!e.dataTransfer.types.includes('Files')) return
        // Sem isto o navegador abre o arquivo e sai da página.
        e.preventDefault()
        if (!enviando) acrescentarImagens([...e.dataTransfer.files], blocoDe(e.target))
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault()
          e.stopPropagation()
          if (menu !== undefined) setMenu(undefined)
          else fechar(false)
        } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.nativeEvent.isComposing) {
          e.preventDefault()
          void salvar()
        }
      }}
    >
      <fieldset className="trava" disabled={enviando}>
      <label htmlFor={`${chave}-titulo`}>Título</label>
      <input
        id={`${chave}-titulo`}
        value={r.titulo}
        onChange={(e) => guardar({ ...r, titulo: e.target.value })}
        onKeyDown={(e) => e.key === 'Enter' && !e.ctrlKey && !e.metaKey && (e.preventDefault(), setFocar(r.blocos[0]?.k))}
        required
        maxLength={300}
        autoFocus
      />
      {!id && (
        <div className="dupla">
          <div>
            <label htmlFor={`${chave}-tipo`}>Tipo</label>
            <select id={`${chave}-tipo`} value={r.tipo} onChange={(e) => guardar({ ...r, tipo: e.target.value })}>
              {Object.entries(TIPOS).map(([v, n]) => <option key={v} value={v}>{n}</option>)}
            </select>
          </div>
          <div>
            <label htmlFor={`${chave}-descricao`}>Descrição de uma linha (opcional)</label>
            <input id={`${chave}-descricao`} value={r.resumo} onChange={(e) => guardar({ ...r, resumo: e.target.value })} maxLength={1000} />
          </div>
        </div>
      )}

      {conflito && (
        <section aria-label="Conflito">
          <Aviso erro>
            {nome(conflito.autor)} salvou a revisão {conflito.numero} enquanto você editava. O seu texto continua abaixo.
            Compare: <b>−</b> só na versão atual, <b>+</b> só no seu texto.
            {conflito.titulo !== r.titulo && <> O título atual é “{conflito.titulo}”.</>}
          </Aviso>
          <Diff blocos={comparar(semQuebraFinal(conflito.conteudo), semQuebraFinal(mascarar(conteudo)))} />
          <div className="acoes">
            <button type="button" onClick={() => (guardar({ ...r, base: conflito.numero }), setFalha(undefined))}>
              Continuar sobre a versão atual
            </button>
          </div>
        </section>
      )}

      {markdown !== undefined ? (
        <>
          <label htmlFor={`${chave}-md`}>Markdown</label>
          <textarea
            id={`${chave}-md`}
            className="mono"
            rows={12}
            value={markdown}
            onChange={(e) => {
              setMarkdown(e.target.value)
              guardar({ ...r, blocos: analisar(e.target.value).map(comChave) })
            }}
          />
        </>
      ) : (
        r.blocos.map((b, i) => (
          <fieldset
            key={b.k}
            data-bloco={b.k}
            className="bloco"
            onKeyDown={(e) => {
              if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
                e.preventDefault()
                mover(i, e.key === 'ArrowUp' ? -1 : 1)
                setFocar(b.k)
              }
            }}
          >
            <legend>{NOMES[b.tipo]}</legend>
            <div className="bloco-acoes">
              <button type="button" aria-label={`Subir bloco ${i + 1}`} disabled={i === 0} onClick={() => mover(i, -1)}>↑</button>
              <button type="button" aria-label={`Descer bloco ${i + 1}`} disabled={i === r.blocos.length - 1} onClick={() => mover(i, 1)}>↓</button>
              <button type="button" aria-label={`Remover bloco ${i + 1}`} onClick={() => remover(i)}>Remover</button>
            </div>
            <Campos
              b={b}
              n={i + 1}
              trocar={(novo) => trocar(i, novo)}
              depois={(tipo) => inserir(i + 1, VAZIOS[tipo]())}
              abrirMenu={() => setMenu(b.k)}
              focar={() => setFocar(b.k)}
              colar={(colados) => {
                const lista = [...r.blocos]
                const vazio = b.tipo === 'texto' && !b.texto
                const chaveados = colados.map(comChave)
                lista.splice(vazio ? i : i + 1, vazio ? 1 : 0, ...chaveados)
                blocos(lista)
              }}
            />
            {menu === b.k && (
              <div className="acoes" role="group" aria-label="Tipo do bloco">
                {ESCRITOS.map((t, j) => (
                  <button key={t} type="button" autoFocus={j === 0} onClick={() => tipar(i, t)}>{NOMES[t]}</button>
                ))}
              </div>
            )}
          </fieldset>
        ))
      )}

      {removido && (
        <Aviso>
          Bloco removido.{' '}
          <button
            type="button"
            onClick={() => {
              const lista = [...r.blocos]
              lista.splice(removido.i, 0, removido.b)
              blocos(lista)
              setRemovido(undefined)
            }}
          >
            Desfazer
          </button>
        </Aviso>
      )}

      <div className="acoes">
        {markdown === undefined &&
          ESCRITOS.map((t) => (
            <button key={t} type="button" onClick={() => inserir(r.blocos.length, VAZIOS[t]())}>+ {NOMES[t]}</button>
          ))}
        {markdown === undefined && <button type="button" onClick={() => arquivos.current!.click()}>+ Imagem</button>}
        <input
          ref={arquivos}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          multiple
          hidden
          onChange={(e) => {
            acrescentarImagens([...e.target.files!])
            e.target.value = ''
          }}
        />
        {/* Em Markdown a imagem a caminho não tem como ser escrita. */}
        <button type="button" className="ligacao" disabled={pendentes.length > 0} onClick={() => setMarkdown(markdown === undefined ? serializar(r.blocos) : undefined)}>
          {markdown === undefined ? 'Editar em Markdown' : 'Voltar aos blocos'}
        </button>
      </div>

      <p className="discreto">Confira se não há senha na imagem. O Lastro não lê o que está escrito nela.</p>
      {recusa && <Aviso erro>{RECUSA}</Aviso>}

      {id !== undefined && (
        <>
          <label htmlFor={`${chave}-motivo`}>Motivo da mudança (opcional)</label>
          <input id={`${chave}-motivo`} value={r.resumo} onChange={(e) => guardar({ ...r, resumo: e.target.value })} maxLength={1000} />
        </>
      )}
      <VaoParaOCofre texto={soTexto} />
      {pedeGrupo && <QuemVeASenha id={`${chave}-grupo`} valor={r.grupo} mudar={(grupo) => guardar({ ...r, grupo })} />}
      {avisar &&
        claras.map((n) => (
          <Aviso erro key={n}>
            Parece senha em claro: <code>{linhas[n].split(':')[0]}: ••••</code>{' '}
            <button
              type="button"
              disabled={pendentes.length > 0}
              onClick={() => {
                const novo = esconder(conteudo, n)
                if (markdown !== undefined) setMarkdown(novo)
                guardar({ ...r, blocos: analisar(novo).map(comChave) })
              }}
            >
              Guardar no cofre
            </button>{' '}
            <button type="button" onClick={() => setIgnoradas([...ignoradas, linhas[n]])}>Não é senha</button>
          </Aviso>
        ))}
      {falha && !conflito && (
        <Aviso erro>
          {explicar(falha)} {falha.incerto && <Conferir />}
          {falha.corpo.campo && falha.corpo.campo !== 'grupo_segredo' && <Link para="/segredos">Ir para Segredos</Link>}
        </Aviso>
      )}
      </fieldset>
      <div className="acoes envio">
        <Envio className="principal" ocupado={enviando} fazendo={id ? 'Salvando…' : 'Publicando…'} disabled={!!conflito || pendentes.length > 0}>{id ? 'Salvar' : 'Publicar'}</Envio>
        <button
          type="button"
          disabled={enviando}
          onClick={() => {
            if (sujo(r) && !confirm('Descartar o que não foi salvo?')) return
            pendentes.forEach((b) => imagens.cancelar(b.k))
            rascunhos.delete(chave)
            setFalha(undefined)
            fechar(true)
          }}
        >
          Cancelar
        </button>
        <span className="discreto">Ctrl+Enter {id ? 'salva' : 'publica'}</span>
        {/* Sempre na tela: é o que anuncia o andamento ao leitor de tela. */}
        <span role="status">{espera}</span>
      </div>
    </form>
  )
}

function Campos({ b, n, trocar, depois, abrirMenu, colar, focar }: {
  b: BlocoEd
  n: number
  trocar: (b: BlocoEd) => void
  depois: (tipo: TipoEscrito) => void
  abrirMenu: () => void
  colar: (b: Bloco[]) => void
  focar: () => void
}) {
  const enter = (e: React.KeyboardEvent, fazer: () => void) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.nativeEvent.isComposing) {
      e.preventDefault()
      fazer()
    }
  }
  if (b.tipo === 'imagem') {
    const envio = b.id ? undefined : imagens.ver(b.k)
    return (
      <>
        {b.id ? (
          <Anexo id={b.id} alt={b.alt} />
        ) : envio && !envio.falha ? (
          <div className="andamento">
            <progress aria-label={`Enviando a imagem do bloco ${n}`} />
            <span className="discreto">Enviando…</span>
            <button type="button" aria-label={`Cancelar o envio do bloco ${n}`} onClick={() => { imagens.cancelar(b.k); focar() }}>Cancelar</button>
          </div>
        ) : (
          <Aviso erro>
            {envio?.falha ?? 'O envio se perdeu: remova o bloco.'}{' '}
            {envio && <button type="button" aria-label={`Tentar de novo o envio do bloco ${n}`} onClick={() => { imagens.repetir(b.k); focar() }}>Tentar de novo</button>}
          </Aviso>
        )}
        <input
          aria-label={`Descrição da imagem do bloco ${n}`}
          aria-describedby={b.alt ? undefined : `sem-descricao-${b.k}`}
          placeholder="Descrição: o que a imagem mostra"
          value={b.alt}
          onChange={(e) => trocar({ ...mudar(b, { alt: e.target.value }), k: b.k })}
        />
        {!b.alt && <p id={`sem-descricao-${b.k}`} className="nota-campo">Sem descrição: leitor de tela, busca e IA não saberão o que a imagem mostra.</p>}
      </>
    )
  }
  if (b.tipo === 'texto')
    return (
      <textarea
        aria-label={`Texto do bloco ${n}`}
        rows={Math.min(Math.max(b.texto.split('\n').length, 2), 16)}
        value={b.texto}
        placeholder="/ escolhe o tipo do bloco"
        onChange={(e) => trocar(mudar(b, { texto: e.target.value }))}
        onKeyDown={(e) => {
          if (e.key === '/' && !b.texto) {
            e.preventDefault()
            abrirMenu()
          } else if (b.texto.endsWith('\n') && e.currentTarget.selectionStart === b.texto.length) {
            // Enter numa linha vazia no fim abre o próximo bloco.
            enter(e, () => {
              trocar(mudar(b, { texto: b.texto.replace(/\n+$/, '') }))
              depois('texto')
            })
          }
        }}
        onPaste={(e) => {
          const texto = e.clipboardData.getData('text')
          if (!pareceFicha(texto)) return
          e.preventDefault()
          colar(deFicha(texto))
        }}
      />
    )
  if (b.tipo === 'codigo')
    return (
      <>
        <input aria-label={`Linguagem do bloco ${n}`} placeholder="linguagem (opcional)" value={b.linguagem} onChange={(e) => trocar(mudar(b, { linguagem: e.target.value.replace(/[`\n]/g, '') }))} />
        <textarea aria-label={`Código do bloco ${n}`} className="mono" rows={Math.min(Math.max(b.codigo.split('\n').length, 3), 16)} value={b.codigo} onChange={(e) => trocar(mudar(b, { codigo: e.target.value }))} />
      </>
    )
  if (b.tipo === 'senha')
    return (
      <div className="par">
        <input aria-label={`Nome da senha do bloco ${n}`} value={b.nome} onChange={(e) => trocar(mudar(b, { nome: e.target.value.replace(/[:|]/g, '') }))} />
        <input
          aria-label={`Valor da senha do bloco ${n}`}
          type="password"
          autoComplete="new-password"
          value={b.valor}
          placeholder={b.marcador ? 'guardada no cofre; digite para trocar' : 'vai para o cofre'}
          onChange={(e) => trocar(mudar(b, { valor: e.target.value.replace(/\|/g, '') }))}
          onKeyDown={(e) => enter(e, () => depois('texto'))}
        />
      </div>
    )
  const campo = (i: number, parte: Partial<{ nome: string; valor: string }>) =>
    trocar(mudar(b, { campos: b.campos.map((c, j) => (j === i ? { ...c, ...parte } : c)) }))
  const novaLinha = (e: React.KeyboardEvent<HTMLInputElement>) =>
    enter(e, () => {
      const form = e.currentTarget.closest('fieldset')!
      trocar(mudar(b, { campos: [...b.campos, { nome: '', valor: '' }] }))
      requestAnimationFrame(() => [...form.querySelectorAll<HTMLInputElement>('.par input:first-child')].at(-1)?.focus())
    })
  return (
    <>
      {b.campos.map((c, i) => (
        <div className="par" key={i}>
          <input aria-label={`Nome do campo ${i + 1} do bloco ${n}`} placeholder="Campo" value={c.nome} onChange={(e) => campo(i, { nome: e.target.value.replace(/:/g, '') })} onKeyDown={novaLinha} />
          <input aria-label={`Valor do campo ${i + 1} do bloco ${n}`} placeholder="Valor" value={c.valor} onChange={(e) => campo(i, { valor: e.target.value })} onKeyDown={novaLinha} />
        </div>
      ))}
      <button type="button" className="ligacao" onClick={() => trocar(mudar(b, { campos: [...b.campos, { nome: '', valor: '' }] }))}>+ campo</button>
    </>
  )
}

/** Editor de uma informação que já existe: busca a versão atual e abre sobre ela. */
export function rascunhoDeDocumento(d: Documento) {
  return rascunhoDe(d.titulo, d.conteudo, d.numero)
}
