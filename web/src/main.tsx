import '@fontsource/ibm-plex-mono/latin-400.css'
import '@fontsource/ibm-plex-mono/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import './estilo.css'
import './tema'

import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { api, type Categoria, ErroApi, type Eu, type Item, type Segredo, sessao } from './api'
import { Entrada } from './calado'
import { Casca } from './casca'
import { Lentos, Situacao, useDados } from './comum'
import { App } from './contexto'
import { CriarConta, Entrar } from './entrar'
import { Referencias } from './markdown'
import { PrimeiraSenha } from './primeiro'
import { limpar, pendente } from './rascunhos'
import { guardar } from './rota'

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
      <main className="espera">
        <Situacao dados={undefined} erro={config.erro ?? falha} repetir={() => (config.recarregar(), conferir())} />
      </main>
    )
  if (eu === null)
    return (
      <Entrada>
        {falha && <Situacao dados={undefined} erro={falha} repetir={conferir} />}
        {config.dados.primeiro_acesso ? (
          <CriarConta codigo={config.dados.codigo} entrou={entrou} />
        ) : (
          <Entrar ad={config.dados.ad} entrou={entrou} />
        )}
      </Entrada>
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
  const documentos = useDados(() => api<{ itens: Item[] }>('GET', '/documentos?catalogo=true'), `docs ${versao}`)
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
      <main className="espera">
        <Situacao dados={undefined} erro={canais.erro} repetir={canais.recarregar} />
        {children}
      </main>
    )
  return (
    <App value={{ eu, cofre, ad, versao, atualizar, categorias: ultimo.categorias }}>
      <Referencias value={{ ...ultimo, catalogoPronto: !!documentos.dados }}>
        <Casca sair={sair} aberto={aberto} />
        {children}
      </Referencias>
    </App>
  )
}

createRoot(document.getElementById('raiz')!).render(
  <>
    <Raiz />
    <Lentos />
  </>,
)
