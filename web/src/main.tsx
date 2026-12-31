import '@fontsource/ibm-plex-mono/latin-400.css'
import '@fontsource/ibm-plex-mono/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import './estilo.css'

import { useContext, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { Administrar, type Alvo } from './admin'
import { api, type Categoria, type Espaco, ErroApi, type Eu, type Item, type Segredo, sessao } from './api'
import { acharCanal, enderecoDo } from './canais'
import { Canal } from './canal'
import { Lentos, Link, Situacao, useDados } from './comum'
import { App } from './contexto'
import { Comparar, Historico, Ler } from './documento'
import { Editor, rascunhoDe } from './editor'
import { CriarConta, Entrar } from './entrar'
import { Lateral, TrocaRapida } from './lateral'
import { Referencias } from './markdown'
import { Novidades } from './novidades'
import { Gente } from './pessoas'
import { AvisosDaConta, PrimeiraSenha } from './primeiro'
import { QuemAcessa, type Lugar } from './acesso'
import { Registros } from './registros'
import { limpar, pendente, rascunhos } from './rascunhos'
import { guardar, ir, useRota } from './rota'
import { Segredos } from './segredos'

type Config = { ad: boolean; cofre: boolean; aberto: boolean; primeiro_acesso: boolean; codigo: boolean }

function Raiz() {
  const [eu, setEu] = useState<Eu | null>()
  const [vencida, setVencida] = useState(false)
  const [versao, setVersao] = useState(0)
  const config = useDados(() => api<Config>('GET', '/config'), '')
  const [falha, setFalha] = useState<ErroApi>()

  function entrou(novo: Eu) {
    // Outra pessoa na mesma aba não pode herdar tela nem rascunho.
    if (eu && eu.login !== novo.login) {
      limpar()
      location.assign('/')
      return
    }
    sessao(novo.csrf, () => setVencida(true))
    setEu(novo)
    setVencida(false)
    setVersao((v) => v + 1)
  }

  const conferir = () => {
    setFalha(undefined)
    api<Eu>('GET', '/sessao').then(entrou, (e: ErroApi) => (e.status === 401 ? setEu(null) : setFalha(e)))
  }
  useEffect(conferir, [])

  // `AUTH_MODE=none`: sem sessão, abre uma sem pedir senha.
  const abrir = () =>
    api<Eu>('POST', '/sessao/aberta').then(entrou, (e: ErroApi) => (e.status === 401 ? undefined : setFalha(e)))
  const semSessao = eu === null && !!config.dados?.aberto && !config.dados.primeiro_acesso
  useEffect(() => {
    if (semSessao) void abrir()
  }, [semSessao])

  if (!config.dados || eu === undefined)
    return (
      <main className="entrar">
        <Situacao dados={undefined} erro={config.erro ?? falha} repetir={() => (config.recarregar(), conferir())} />
      </main>
    )
  if (eu === null)
    return (
      <main className="entrar">
        {falha && <Situacao dados={undefined} erro={falha} repetir={conferir} />}
        {config.dados.primeiro_acesso ? (
          <CriarConta codigo={config.dados.codigo} entrou={entrou} />
        ) : (
          <Entrar ad={config.dados.ad} entrou={entrou} />
        )}
      </main>
    )
  const sair = async () => {
    if (pendente() && !confirm('Há texto não salvo, que será perdido. Sair mesmo assim?')) return
    await api('DELETE', '/sessao').catch(() => {})
    limpar()
    guardar(null)
    location.assign('/')
  }
  if (eu.provisoria) return <PrimeiraSenha eu={eu} feito={conferir} sair={() => void sair()} />
  return (
    <Sessao
      eu={eu}
      cofre={config.dados.cofre}
      ad={config.dados.ad}
      aberto={config.dados.aberto}
      versao={versao}
      atualizar={() => setVersao((v) => v + 1)}
      sair={() => void sair()}
    >
      {vencida && <Vencida ad={config.dados.ad} continuar={config.dados.aberto ? () => void abrir() : undefined} entrou={entrou} />}
    </Sessao>
  )
}
/** A entrada por cima de tudo: nada é desmontado, então o texto digitado continua lá. */
function Vencida({ ad, continuar, entrou }: { ad: boolean; continuar?: () => void; entrou: (eu: Eu) => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => ref.current?.showModal(), [])
  return (
    <dialog ref={ref} aria-label="Sessão vencida" onClose={() => ref.current?.showModal()} onCancel={(e) => e.preventDefault()}>
      <p role="alert">A sessão venceu. Entre de novo para continuar de onde parou.</p>
      {continuar ? <button type="button" className="principal" onClick={continuar}>Continuar</button> : <Entrar ad={ad} entrou={entrou} />}
      <Lentos />
    </dialog>
  )
}


/** Contexto da sessão: canais visíveis, documentos para `[[ligações]]` e rótulos de segredos. */
function Sessao({ eu, cofre, ad, aberto, versao, atualizar, sair, children }: {
  eu: Eu
  cofre: boolean
  ad: boolean
  aberto: boolean
  versao: number
  atualizar: () => void
  sair: () => void
  children: React.ReactNode
}) {
  const canais = useDados(() => api<{ categorias: Categoria[] }>('GET', '/canais'), `canais ${versao}`)
  const documentos = useDados(() => api<{ itens: Item[] }>('GET', '/documentos'), `docs ${versao}`)
  const segredos = useDados(() => (cofre ? api<{ itens: Segredo[] }>('GET', '/segredos') : Promise.resolve({ itens: [] })), `segredos ${versao}`)
  // Guarda o que já veio, para a tela não piscar enquanto recarrega.
  const [ultimo, setUltimo] = useState<{ categorias?: Categoria[]; documentos: Item[]; segredos: Segredo[] }>({ documentos: [], segredos: [] })
  useEffect(() => {
    setUltimo((a) => ({
      categorias: canais.dados?.categorias ?? a.categorias,
      documentos: documentos.dados?.itens ?? a.documentos,
      segredos: segredos.dados?.itens ?? a.segredos,
    }))
  }, [canais.dados, documentos.dados, segredos.dados])

  if (!ultimo.categorias)
    return (
      <main className="entrar">
        <Situacao dados={undefined} erro={canais.erro} repetir={canais.recarregar} />
        {children}
      </main>
    )
  return (
    <App value={{ eu, cofre, ad, versao, atualizar, categorias: ultimo.categorias }}>
      <Referencias value={ultimo}>
        <Casca sair={sair} aberto={aberto} />
        {children}
      </Referencias>
    </App>
  )
}

function Casca({ sair, aberto: semLogin }: { sair: () => void; aberto: boolean }) {
  const { categorias, eu } = useContext(App)
  const { partes, busca, caminho } = useRota()
  const [menu, setMenu] = useState(false)
  const [troca, setTroca] = useState(false)
  const [administrar, setAdministrar] = useState<Alvo>()
  const [acesso, setAcesso] = useState<Lugar>()
  const [espaco, setEspaco] = useState<Espaco>('humano')
  /** Último canal de cada espaço, só em memória. */
  const [ultimos, setUltimos] = useState<Partial<Record<Espaco, number>>>({})
  const manterMenu = useRef(false)
  const centro = useRef<HTMLElement>(null)

  const [primeiro, id, acao] = partes
  const numero = (n: string) => Number(busca.get(n)) || 0
  const espacoDe = (canal?: number) => acharCanal(categorias, canal)?.grupo.espaco
  const primeiroDe = (e: Espaco) => categorias.filter((g) => g.espaco === e).flatMap((g) => g.canais).find((c) => !c.arquivado_em)
  const primeiroCanal = primeiroDe('humano')
  const doEndereco = primeiro === 'canais' ? parseInt(id ?? '', 10) : undefined
  const documento = primeiro === 'documentos' && /^\d+$/.test(id ?? '') ? id : undefined
  const comparando = documento && acao === 'diff'
  const painel = documento && !comparando && (!acao || acao === 'editar' || acao === 'historico')
  const canalAtual = doEndereco ?? ultimos[espaco]
  const semCanalNaIa = primeiro === 'ia' && eu.poderes.includes('espaco_ia')
  const noCentro = semCanalNaIa ? 'ia' : espacoDe(doEndereco)
  const lembrar = (e: Espaco, canal: number) => setUltimos((u) => ({ ...u, [e]: canal }))
  function trocarEspaco(e: Espaco) {
    const alvo = acharCanal(categorias, ultimos[e])?.canal ?? primeiroDe(e)
    // No celular o menu fica aberto, para escolher o canal do outro espaço.
    manterMenu.current = true
    setEspaco(e)
    ir(alvo ? enderecoDo(alvo) : e === 'ia' ? '/ia' : '/')
  }
  const fecharPainel = () => {
    const c = acharCanal(categorias, canalAtual ?? primeiroCanal?.id)?.canal
    ir(c ? enderecoDo(c) : '/novidades')
  }

  useEffect(() => {
    if (!noCentro) return
    setEspaco(noCentro)
    if (doEndereco) lembrar(noCentro, doEndereco)
  }, [doEndereco, noCentro, caminho])
  // O primeiro canal da IA pode nascer com a tela vazia aberta.
  useEffect(() => {
    const c = primeiroDe('ia')
    if (semCanalNaIa && c) ir(enderecoDo(c))
  }, [caminho, primeiroDe('ia')?.id])
  useEffect(() => {
    if (caminho === '/' && primeiroCanal) ir(enderecoDo(primeiroCanal))
  }, [caminho, primeiroCanal?.id])
  useEffect(() => {
    if (!manterMenu.current) setMenu(false)
    manterMenu.current = false
    if (!documento) document.title = 'Lastro'
  }, [caminho])

  const fechar = useRef(fecharPainel)
  fechar.current = fecharPainel
  const aberto = useRef(painel)
  aberto.current = painel
  useEffect(() => {
    const tecla = (e: KeyboardEvent) => {
      const alvo = e.target as HTMLElement
      if (e.defaultPrevented || document.querySelector('dialog[open]')) return
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        return setTroca(true)
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const campo = alvo.closest('input, textarea, select, [contenteditable]')
      if (e.key === 'Escape') {
        const aberta = alvo.closest('article')?.querySelector<HTMLButtonElement>('.ver-diff[aria-expanded="true"]')
        if (aberta) aberta.click()
        else if (aberto.current && !campo) fechar.current()
        else setMenu(false)
        return
      }
      if (campo) return
      if (e.key === '/') {
        e.preventDefault()
        setMenu(true)
        requestAnimationFrame(() => document.getElementById('busca')?.focus())
      } else if (e.key === 'j' || e.key === 'k') {
        const artigos = [...document.querySelectorAll<HTMLElement>('.centro article')]
        const i = artigos.indexOf(document.activeElement?.closest('article') as HTMLElement)
        // Sem nada focado, começa pela mais nova: embaixo no canal, em cima em Novidades.
        const inicio = document.querySelector('.centro article.info') ? artigos.length - 1 : 0
        artigos[i < 0 ? inicio : Math.min(Math.max(i + (e.key === 'j' ? 1 : -1), 0), artigos.length - 1)]?.focus()
      } else if (e.key === 'd') {
        document.activeElement?.closest('article')?.querySelector<HTMLButtonElement>('.ver-diff')?.click()
      }
    }
    addEventListener('keydown', tecla)
    return () => removeEventListener('keydown', tecla)
  }, [])

  const achado = acharCanal(categorias, canalAtual)
  const admin = achado && achado.canal.nivel >= 3 && (
    <>
      {achado.grupo.espaco === 'humano' && <button type="button" onClick={() => setAcesso(achado)}>Quem acessa</button>}
      <button type="button" onClick={() => setAdministrar(achado)}>Editar canal</button>
    </>
  )

  let tela
  if (primeiro === 'novidades') tela = <Novidades />
  else if (primeiro === 'segredos') tela = <Segredos />
  else if (primeiro === 'pessoas') tela = <Gente />
  else if (primeiro === 'registros' && eu.poderes.includes('auditoria')) tela = <Registros />
  else if (primeiro === 'novo') tela = <Nova titulo={busca.get('titulo') ?? ''} canal={canalAtual ?? primeiroCanal?.id} />
  else if (comparando) tela = <Comparar id={documento} de={numero('de')} ate={numero('ate')} />
  else if (semCanalNaIa) tela = <IaVazia />
  else if (primeiro && primeiro !== 'canais' && !painel) tela = <><h1>Não encontrado</h1><p><Link para="/">Ir para o início</Link></p></>

  return (
    <div className="casca" data-painel={!!painel} data-menu={menu}>
      <div className="barra">
        <button type="button" aria-expanded={menu} onClick={() => setMenu(!menu)}>Menu</button>
      </div>
      <Lateral espaco={espaco} trocarEspaco={trocarEspaco} canalAtual={canalAtual} caminho={caminho} sair={sair} foi={() => setMenu(false)} administrar={setAdministrar} />
      <main className="centro" ref={centro}>
        {semLogin && <p className="faixa">Aberto neste computador, sem login.</p>}
        <AvisosDaConta />
        {tela ? (
          <div className="folha"><div className="pagina">{tela}</div></div>
        ) : canalAtual ? (
          <Canal key={canalAtual} id={canalAtual} admin={admin} />
        ) : (
          <div className="folha"><p role="status">{primeiroCanal ? 'Escolha um canal.' : 'Nenhum canal visível para a sua conta.'}</p></div>
        )}
      </main>
      {painel && (
        <aside className="painel" aria-label="Informação">
          <div className="acoes"><button type="button" onClick={fecharPainel}>Fechar</button></div>
          {acao === 'historico' ? (
            <Historico key={id} id={documento} />
          ) : (
            <Ler
              key={id}
              id={documento}
              editar={acao === 'editar'}
              canal={(c) => {
                // Endereço direto de uma informação: o centro mostra o canal dela.
                const e = espacoDe(c)
                if (!e || ultimos[espaco]) return
                setEspaco(e)
                lembrar(e, c)
              }}
            />
          )}
        </aside>
      )}
      {troca && <TrocaRapida fechar={() => setTroca(false)} foi={() => setMenu(false)} />}
      {administrar && (
        <Administrar
          alvo={administrar}
          fechar={() => setAdministrar(undefined)}
          quemAcessa={(l) => {
            setAdministrar(undefined)
            setAcesso(l)
          }}
        />
      )}
      {acesso && (
        <QuemAcessa
          key={acesso.canal?.id ?? `g${acesso.grupo.id}`}
          lugar={acesso}
          verGrupo={() => setAcesso({ grupo: acesso.grupo })}
          fechar={() => setAcesso(undefined)}
        />
      )}
    </div>
  )
}

function IaVazia() {
  return (
    <>
      <h1>O espaço IA está vazio</h1>
      <p>Aqui ficam o que as IAs escrevem e os rascunhos para elas. Quem organiza os grupos e canais é a própria IA.</p>
      <p className="discreto">Só quem tem permissão vê este espaço. Você também pode criar um grupo pela lateral.</p>
    </>
  )
}

/** Criar a partir de um `[[link]]` sem destino. */
function Nova({ titulo, canal }: { titulo: string; canal?: number }) {
  if (!canal) return <p role="status">Abra um canal antes de criar.</p>
  const chave = `novo:${canal} ${titulo}`
  return (
    <>
      <h1>Nova informação</h1>
      <Editor
        key={chave}
        chave={chave}
        inicial={rascunhos.get(chave) ?? rascunhoDe(titulo, '', 0)}
        canalId={canal}
        salvo={(r) => ir(`/documentos/${r.id}`)}
        fechar={() => ir('/')}
      />
    </>
  )
}

createRoot(document.getElementById('raiz')!).render(
  <>
    <Raiz />
    <Lentos />
  </>,
)
