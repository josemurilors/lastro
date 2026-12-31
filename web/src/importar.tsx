/** Importar um livro pela tela (docs/importar-livros.md): enviar, esperar, conferir a prévia e gravar. */
import { memo, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { api, ErroApi, explicar } from './api'
import { Aviso, Campo, Dialogo, Envio, obrigatorio, useCampos } from './comum'
import { App } from './contexto'
import { type Capitulo, type Edicoes, type Escolha, type Importacao, montar } from './importacao'
import { ir } from './rota'

type Rascunho = { edicoes: Edicoes; grupo: string; canal: string }
/** Edições por importação, só na memória da aba: fechar o diálogo ou vencer a sessão não as perde. */
const rascunhos = new Map<string, Rascunho>()

/** Gravações por importação, fora do diálogo: fechar e reabrir não manda outra. A que deu certo fica. */
const gravacoes = new Map<string, { pedido: Promise<{ canal_id: number }>; grupo: string; canal: string }>()

/** A importação que o servidor tem agora para quem pede; `undefined` se não há. */
const noServidor = (sinal?: AbortSignal) =>
  api<Importacao>('GET', '/importacoes/atual', undefined, sinal).catch((e) => {
    if (e instanceof ErroApi && e.status === 404) return undefined
    throw e
  })

/**
 * Apaga o que um envio cancelado deixou no servidor. Nunca o que já existia (`antes`) nem o de
 * outro arquivo, enviado por outra aba.
 */
async function desfazerEnvio(arquivo: File, antes?: string) {
  const resumo = await crypto.subtle.digest('SHA-256', await arquivo.arrayBuffer())
  const sha = Array.from(new Uint8Array(resumo), (b) => b.toString(16).padStart(2, '0')).join('')
  // shortcut: registro que surja mais de 3,5 s depois fica convertendo, com Cancelar ao reabrir.
  for (const espera of [0, 500, 1000, 2000]) {
    await new Promise((r) => setTimeout(r, espera))
    const nova = await noServidor()
    if (nova && nova.id !== antes && nova.sha256 === sha) return api('DELETE', `/importacoes/${nova.id}`)
  }
}

const frase = (e: unknown) => {
  if (!(e instanceof ErroApi)) return explicar(e)
  // O texto do 503 ensina um comando: sem ponto no fim, que iria junto na cópia.
  if (e.status === 503) return e.message.charAt(0).toUpperCase() + e.message.slice(1)
  // Os 429 e 422 genéricos falam de senha e de campo de página.
  if (e.status === 422 && e.corpo.campo) return `O nome do ${e.corpo.campo} parece conter uma senha ou chave. Escolha outro.`
  if (e.status === 404) return 'Esta importação não existe mais: venceu, foi cancelada ou já foi aplicada. Confira o canal antes de enviar de novo.'
  return explicar(e)
}

export function Importar({ fechar }: { fechar: () => void }) {
  /** `undefined`: ainda perguntando; `null`: não há importação. */
  const [atual, setAtual] = useState<Importacao | null>()
  const [envio, setEnvio] = useState<{ nome: string; corte: AbortController }>()
  const [erro, setErro] = useState<string>()
  const [gravando, setGravando] = useState(false)
  const [importado, setImportado] = useState(false)
  const titulo = useRef<HTMLHeadingElement>(null)

  const carregar = useCallback(async (id: string) => {
    try {
      setAtual(await api<Importacao>('GET', `/importacoes/${id}`))
    } catch (e) {
      setAtual(null)
      if (!(e instanceof ErroApi && e.status === 404 && id === 'atual')) setErro(frase(e))
    }
  }, [])
  useEffect(() => void carregar('atual'), [carregar])

  // Consulta só enquanto converte e com a aba à vista.
  useEffect(() => {
    if (atual?.estado !== 'convertendo') return
    let vivo = true
    let indo = false
    let relogio: ReturnType<typeof setTimeout>
    const corte = new AbortController()
    const marcar = () => {
      clearTimeout(relogio)
      if (vivo && !indo && !document.hidden) relogio = setTimeout(consultar, 2000)
    }
    async function consultar() {
      indo = true
      try {
        const nova = await api<Importacao>('GET', `/importacoes/${atual!.id}`, undefined, corte.signal)
        if (vivo) setAtual(nova), setErro(undefined)
      } catch (e) {
        if (vivo) setErro(frase(e))
        if (vivo && e instanceof ErroApi && e.status === 404) setAtual(null)
      }
      indo = false
      marcar()
    }
    document.addEventListener('visibilitychange', marcar)
    marcar()
    return () => {
      vivo = false
      corte.abort()
      clearTimeout(relogio)
      document.removeEventListener('visibilitychange', marcar)
    }
  }, [atual?.id, atual?.estado])

  const etapa = envio ? 'enviando' : atual === undefined ? 'procurando' : (atual?.estado ?? 'escolher')
  const anuncio = gravando ? 'Importando…' : {
    procurando: 'Procurando uma importação em andamento…',
    escolher: 'Escolha um arquivo.',
    enviando: `Enviando ${envio?.nome}…`,
    convertendo: `Convertendo ${atual?.arquivo}. Pode fechar e voltar depois.`,
    pronta: `Prévia pronta: ${atual?.previa?.capitulos.length} capítulos. Nada foi gravado ainda.`,
    falhou: 'A conversão falhou.',
  }[etapa]
  // O controle focado some a cada etapa. `Layout`: antes de alguém agir na etapa nova.
  useLayoutEffect(() => {
    if (etapa !== 'procurando') titulo.current?.focus()
  }, [etapa])
  // O botão que pediu a gravação fica desabilitado e perderia o foco.
  useLayoutEffect(() => {
    if (gravando) titulo.current?.focus({ preventScroll: true })
  }, [gravando])

  async function enviar(arquivo: File | undefined) {
    if (!arquivo) return
    const corte = new AbortController()
    setEnvio({ nome: arquivo.name, corte })
    setErro(undefined)
    setImportado(false)
    let antes: string | undefined
    let mandou = false
    try {
      antes = (await noServidor(corte.signal))?.id
      mandou = true
      const { id } = await api<{ id: string }>('POST', `/importacoes?nome=${encodeURIComponent(arquivo.name)}`, arquivo, corte.signal)
      await carregar(id)
      if (corte.signal.aborted) await descartar(id)
    } catch (e) {
      const x = e as ErroApi
      if (corte.signal.aborted) {
        // O servidor pode já ter recebido o arquivo inteiro.
        const falha = mandou ? await desfazerEnvio(arquivo, antes).then(() => undefined, frase) : undefined
        await carregar('atual')
        if (falha) setErro(`Não deu para confirmar o cancelamento. ${falha}`)
      } else if (x.status === 409 && x.corpo.id) await carregar(x.corpo.id), setErro(explicar(x))
      else setErro(x.status === 429 && !x.corpo.erro?.startsWith('muitas') ? 'Você já enviou 20 arquivos na última hora. Espere um pouco e envie de novo.' : frase(x))
    }
    setEnvio(undefined)
  }

  async function descartar(id: string) {
    try {
      await api('DELETE', `/importacoes/${id}`)
    } catch (e) {
      if (!(e instanceof ErroApi && e.status === 404)) return setErro(frase(e))
    }
    rascunhos.delete(id)
    setErro(undefined)
    setAtual(null)
  }

  return (
    <Dialogo titulo="Importar livro" fechar={fechar}>
      {/* Soltar fora da área não pode trocar a página pelo arquivo. */}
      <div className="importar" onDragOver={(e) => e.preventDefault()} onDrop={(e) => e.preventDefault()}>
        <div role="status">
          <h3 ref={titulo} tabIndex={-1}>{anuncio}</h3>
        </div>
        {importado && etapa === 'escolher' && <Aviso>O livro foi importado.</Aviso>}
        {atual?.estado === 'falhou' && !envio && <Aviso erro>{atual.erro}</Aviso>}
        {erro && etapa !== 'pronta' && <Aviso erro>{erro}</Aviso>}
        {(etapa === 'escolher' || etapa === 'falhou') && (
          <>
            <div className="soltar" onDrop={(e) => (e.preventDefault(), void enviar(e.dataTransfer.files[0]))}>
              <label htmlFor="i-arquivo">Arquivo do livro: Markdown, EPUB ou PDF com texto</label>
              <input
                id="i-arquivo"
                type="file"
                accept=".md,.markdown,.txt,.epub,.pdf"
                onChange={(e) => {
                  void enviar(e.target.files?.[0])
                  e.target.value = ''
                }}
              />
              <p className="discreto">Escolha ou arraste para cá. PDF escaneado ainda não entra.</p>
            </div>
            <div className="acoes">
              <button type="button" onClick={fechar}>Fechar</button>
            </div>
          </>
        )}
        {(etapa === 'enviando' || etapa === 'convertendo') && (
          <>
            <progress aria-label={anuncio} />
            <div className="acoes">
              <button type="button" onClick={() => (envio ? envio.corte.abort() : void descartar(atual!.id))}>Cancelar</button>
              <button type="button" onClick={fechar}>Fechar</button>
            </div>
          </>
        )}
        {etapa === 'procurando' && (
          <div className="acoes">
            <button type="button" onClick={fechar}>Fechar</button>
          </div>
        )}
        {etapa === 'pronta' && atual?.previa && (
          <Previa
            key={atual.id}
            importacao={atual}
            previa={atual.previa}
            erroDeFora={erro}
            fechar={fechar}
            gravando={setGravando}
            importada={() => (setImportado(true), setAtual(null))}
            descartar={() => confirm('Descartar a prévia e as suas edições?') && void descartar(atual.id)}
          />
        )}
      </div>
    </Dialogo>
  )
}

const tamanho = (b: number) => (b < 1024 ? `${b} bytes` : `${Math.round(b / 1024)} KB`)
const igual = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase()

function Previa({ importacao, previa, erroDeFora, fechar, gravando, importada, descartar }: {
  importacao: Importacao
  previa: NonNullable<Importacao['previa']>
  erroDeFora?: string
  fechar: () => void
  gravando: (sim: boolean) => void
  /** A gravação pedida por um diálogo já fechado deu certo. */
  importada: () => void
  descartar: () => void
}) {
  const { categorias, atualizar } = useContext(App)
  const [r, setR] = useState<Rascunho>(
    () => rascunhos.get(importacao.id) ?? { edicoes: {}, grupo: '', canal: previa.titulo ?? importacao.arquivo.replace(/\.[^.]+$/, '') },
  )
  rascunhos.set(importacao.id, r)
  const [ocupado, setOcupado] = useState(() => gravacoes.has(importacao.id))
  /** A recusa e o destino a que ela responde. */
  const [recusa, setRecusa] = useState<{ erro: ErroApi; grupo: string; canal: string }>()
  const aviso = useRef<HTMLDivElement>(null)
  useEffect(() => aviso.current?.focus(), [recusa])
  useLayoutEffect(() => {
    gravando(ocupado)
    return () => gravando(false)
  }, [ocupado, gravando])
  const montada = useRef(true)
  // Reaberto no meio de uma gravação: espera o desfecho dela, sem navegar.
  useEffect(() => {
    montada.current = true
    const antiga = gravacoes.get(importacao.id)
    antiga?.pedido.then(
      () => montada.current && importada(),
      (erro) => montada.current && (setRecusa({ ...antiga, erro }), setOcupado(false)),
    )
    return () => void (montada.current = false)
  }, [])
  const campos = useCampos({
    grupo: obrigatorio('Diga o grupo. Ex.: Estante', 100),
    canal: obrigatorio('Dê um nome ao canal.', 100),
  })
  const mudar = useCallback((origem: number, muda: Escolha) => {
    setR((a) => ({ ...a, edicoes: { ...a.edicoes, [origem]: { ...a.edicoes[origem], ...muda } } }))
  }, [])

  const itens = montar(previa.capitulos, r.edicoes)
  const primeiro = itens[0]?.origem
  const grupos = categorias.filter((g) => g.espaco === 'ia' && !g.arquivada_em)
  const ocupados = grupos.filter((g) => igual(g.nome, r.grupo)).flatMap((g) => g.canais).some((c) => igual(c.nome, r.canal))
  const doMesmo = importacao.mesmo_arquivo.some((m) => igual(m.grupo, r.grupo) && igual(m.canal, r.canal))
  const podeAtualizar = doMesmo || (!!recusa?.erro.corpo.pode_atualizar && igual(recusa.grupo, r.grupo) && igual(recusa.canal, r.canal))
  const retiradas = previa.capitulos.flatMap((c) => c.retiradas.map((x) => ({ ...x, c })))

  async function aplicar(form: HTMLFormElement, atualizarLivro: boolean) {
    const id = importacao.id
    if (gravacoes.has(id) || !campos.conferir(form)) return
    setOcupado(true)
    setRecusa(undefined)
    const destino = { grupo: r.grupo.trim(), canal: r.canal.trim() }
    const pedido = api<{ canal_id: number }>('POST', `/importacoes/${id}/aplicar`, { ...destino, atualizar: atualizarLivro, capitulos: itens })
    gravacoes.set(id, { ...destino, pedido })
    try {
      const feito = await pedido
      rascunhos.delete(id)
      atualizar()
      // Fechado no meio: a árvore atualiza, mas a tela de agora não muda.
      if (!montada.current) return
      fechar()
      ir(`/canais/${feito.canal_id}`)
    } catch (e) {
      gravacoes.delete(id)
      setRecusa({ ...destino, erro: e as ErroApi })
      setOcupado(false)
    }
  }

  return (
    <form
      noValidate
      // Enter num campo não pode importar o livro sem querer.
      onKeyDown={(e) => e.key === 'Enter' && (e.target as Element).tagName === 'INPUT' && e.preventDefault()}
      onSubmit={(e) => (e.preventDefault(), void aplicar(e.currentTarget, false))}
    >
      <p className="discreto">
        {importacao.arquivo}
        {previa.autor && ` · ${previa.autor}`}
      </p>
      <Campo campos={campos} rotulo="Grupo na IA" id="i-grupo" name="grupo" list="i-grupos" autoComplete="off" maxLength={100}
        dica="Escolha um existente ou escreva um novo." value={r.grupo} onChange={(e) => setR({ ...r, grupo: e.target.value })} />
      <datalist id="i-grupos">
        {grupos.map((g) => <option key={g.id} value={g.nome} />)}
      </datalist>
      <Campo campos={campos} rotulo="Nome do canal" id="i-canal" name="canal" autoComplete="off" maxLength={100}
        value={r.canal} onChange={(e) => setR({ ...r, canal: e.target.value })} />
      {ocupados && (
        <Aviso>{doMesmo ? 'Este arquivo já foi importado nesse canal: use Atualizar este livro.' : 'Já existe um canal com esse nome nesse grupo. Escolha outro.'}</Aviso>
      )}
      {!doMesmo && !!importacao.mesmo_arquivo.length && (
        <Aviso>
          Este arquivo já foi importado.{' '}
          {importacao.mesmo_arquivo.map((m) => (
            <button type="button" key={m.canal_id} onClick={() => setR({ ...r, grupo: m.grupo, canal: m.canal })}>
              Usar {m.grupo} / {m.canal}
            </button>
          ))}
        </Aviso>
      )}
      {previa.avisos.map((a, i) => <Aviso key={i}>{a}</Aviso>)}
      {!!retiradas.length && (
        <div className="aviso">
          <p>
            Linhas retiradas por cara de senha: {retiradas.length}. O valor foi trocado por um marcador e não fica guardado.
            A correção é feita na página, depois de importar.
          </p>
          <ul className="marcas" tabIndex={0} aria-label="Linhas retiradas">
            {retiradas.map((x) => (
              <li key={`${x.c.origem}-${x.linha}`}>{r.edicoes[x.c.origem]?.titulo || x.c.titulo}, linha {x.linha}: {x.motivo}</li>
            ))}
          </ul>
        </div>
      )}
      <h3>Capítulos: {itens.length} de {previa.capitulos.length} marcados</h3>
      <ol className="capitulos">
        {previa.capitulos.map((c) => (
          <Linha key={c.origem} c={c} e={r.edicoes[c.origem]} temAnterior={primeiro !== undefined && c.origem > primeiro} mudar={mudar} />
        ))}
      </ol>
      {(recusa || erroDeFora) && (
        <div className="aviso erro" role="alert" tabIndex={-1} ref={aviso}>
          <p>{recusa ? frase(recusa.erro) : erroDeFora}</p>
          {!!(recusa?.erro.corpo.conflitos || recusa?.erro.corpo.barradas) && (
            <ul className="marcas">
              {recusa.erro.corpo.conflitos?.map((x, i) => <li key={i}>{x.pagina ?? 'Página sem título'}: {x.motivo}</li>)}
              {recusa.erro.corpo.barradas?.map((x, i) => <li key={i}>{x.pagina ?? 'Nos nomes, nas descrições ou no texto'}{x.linha ? `, linha ${x.linha}` : ''}: {x.motivo}</li>)}
            </ul>
          )}
        </div>
      )}
      <div className="acoes fixas">
        <Envio className="principal" ocupado={ocupado} fazendo="Importando…" disabled={!itens.length}>Importar</Envio>
        {podeAtualizar && (
          <button type="button" disabled={ocupado || !itens.length} onClick={(e) => void aplicar(e.currentTarget.form!, true)}>
            Atualizar este livro
          </button>
        )}
        <button type="button" onClick={fechar}>Fechar</button>
        <button type="button" disabled={ocupado} onClick={descartar}>Cancelar importação</button>
        {!itens.length && <span>Marque ao menos um capítulo.</span>}
      </div>
    </form>
  )
}

/** Um capítulo da prévia. `memo`: digitar num não redesenha as centenas de outros. */
const Linha = memo(function Linha({ c, e = {}, temAnterior, mudar }: {
  c: Capitulo
  e?: Escolha
  temAnterior: boolean
  mudar: (origem: number, muda: Escolha) => void
}) {
  const [aberto, setAberto] = useState(false)
  const juntado = !!e.juntar && temAnterior
  const descricao = e.descricao ?? c.descricao
  const bytes = new TextEncoder().encode(descricao.trim()).length
  const nome = `${c.origem + 1}: ${c.titulo}`
  return (
    <li className="capitulo">
      <div className="capitulo-nome">
        <input type="checkbox" aria-label={`Importar o capítulo ${nome}`} checked={!e.fora} onChange={(x) => mudar(c.origem, { fora: !x.target.checked })} />
        <input aria-label={`Título do capítulo ${nome}`} placeholder={c.titulo} maxLength={200} autoComplete="off"
          disabled={e.fora || juntado} value={e.titulo ?? c.titulo} onChange={(x) => mudar(c.origem, { titulo: x.target.value })} />
      </div>
      <p className="discreto comeco">{tamanho(c.bytes)} · {c.comeco}</p>
      {c.avisos.map((a, i) => <p key={i} className="nota-campo">{a}</p>)}
      {!!c.retiradas.length && <p className="nota-campo">Linhas retiradas: {c.retiradas.map((x) => x.linha).join(', ')}</p>}
      <label className="marcar">
        <input type="checkbox" aria-label={`Juntar com o anterior o capítulo ${nome}`} disabled={e.fora || !temAnterior}
          checked={juntado} onChange={(x) => mudar(c.origem, { juntar: x.target.checked })} />
        Juntar com o anterior
      </label>
      <details onToggle={(x) => setAberto(x.currentTarget.open)}>
        <summary>{c.secoes.length ? 'Descrição e divisão' : 'Descrição'}</summary>
        {aberto && (
          <fieldset className="trava" disabled={e.fora}>
            <input aria-label={`Descrição do capítulo ${nome}`} maxLength={160} disabled={juntado} value={descricao}
              onChange={(x) => mudar(c.origem, { descricao: x.target.value })} />
            {bytes > 160 && <p className="nota-campo erro" role="alert">A descrição passa de 160 bytes: encurte.</p>}
            {c.secoes.map(({ secao, titulo }) => {
              const corte = e.dividir?.[secao]
              const cortar = (valor?: string) => {
                const dividir = { ...e.dividir }
                if (valor === undefined) delete dividir[secao]
                else dividir[secao] = valor
                mudar(c.origem, { dividir })
              }
              return (
                <div key={secao}>
                  <label className="marcar">
                    <input type="checkbox" checked={corte !== undefined} onChange={(x) => cortar(x.target.checked ? '' : undefined)} />
                    Dividir em “{titulo}”
                  </label>
                  {corte !== undefined && (
                    <input aria-label={`Nome da página que começa em ${titulo}`} placeholder={titulo} maxLength={200} autoComplete="off"
                      value={corte} onChange={(x) => cortar(x.target.value)} />
                  )}
                </div>
              )
            })}
          </fieldset>
        )}
      </details>
    </li>
  )
})
