/** O layout de três áreas, as rotas e os atalhos de teclado. */
import { useContext, useEffect, useRef, useState } from 'react'
import { QuemAcessa, type Lugar } from './acesso'
import { Administrar, type Alvo } from './admin'
import type { Salvo } from './api'
import { Arvore, ESPACOS, Organizar, visiveis } from './arvore'
import { Busca, type Acao } from './busca'
import { Calado } from './calado'
import { acharCanal, enderecoDo, nomeDoGrupo } from './canais'
import { Canal } from './canal'
import { Configuracoes } from './configuracoes'
import { Dialogo, Link } from './comum'
import { App } from './contexto'
import { Pagina, type Modo } from './documento'
import { Editor, rascunhoDe } from './editor'
import { Icone, type NomeDeIcone } from './icones'
import { Importar } from './importar'
import { Inicio } from './inicio'
import { Gente } from './pessoas'
import { rascunhos } from './rascunhos'
import { Registros } from './registros'
import { ir, useRota } from './rota'
import { Segredos } from './segredos'
import { TrocarSenha } from './senha'
import { Divisor, Janela, Tela, useGuardado } from './tela'
import { escolherTema, NOMES_DE_TEMA, temaEscolhido, type Tema } from './tema'

const LARGO = matchMedia('(min-width: 1280px)')
const MEDIO = matchMedia('(min-width: 1024px)')
const ATALHOS = [
  ['Ctrl+K', 'buscar'], ['C', 'nova página'], ['E', 'editar'], ['H', 'histórico'], ['D', 'comparar com a anterior'],
  ['J / K', 'próxima e anterior'], ['[', 'navegação'], [']', 'contexto'], ['Esc', 'fechar o que estiver aberto'], ['?', 'esta lista'],
]

export function Casca({ sair, aberto: semLogin }: { sair: () => void; aberto: boolean }) {
  const { categorias, eu } = useContext(App)
  const { partes, busca, caminho } = useRota()
  const [nav, setNav] = useState(MEDIO.matches)
  const [ctx, setCtx] = useState(LARGO.matches)
  const [largura, setLargura] = useGuardado('nav.largura', 264)
  const [aberto, setAberto] = useState<'busca' | 'atalhos' | 'organizar' | 'senha' | 'importar'>()
  const [administrar, setAdministrar] = useState<Alvo>()
  const [acesso, setAcesso] = useState<Lugar>()
  const [resposta, setResposta] = useState<{ caminho: string; r: Salvo }>()
  /** Só no celular; em tela maior o CSS mostra tudo. */
  const [sistema, setSistema] = useState(false)
  /** Canal da página aberta, para a árvore dizer onde ela está. */
  const [pagina, setPagina] = useState<{ id: string; canal: number }>()
  const [tema, setTema] = useState<Tema>(temaEscolhido)

  const [primeiro, id, acao] = partes
  const doEndereco = primeiro === 'canais' ? parseInt(id ?? '', 10) || 0 : undefined
  const documento = primeiro === 'documentos' && /^\d+$/.test(id ?? '') && (!acao || ['editar', 'historico', 'diff'].includes(acao)) ? id : undefined
  const primeiroCanal = visiveis(categorias, 'humano').flatMap((g) => g.canais).find((c) => !c.arquivado_em)
  /** Onde uma página nova nasce: o canal aberto por último, só em memória. */
  const ultimo = useRef<number>(undefined)
  if (doEndereco) ultimo.current = doEndereco
  const nova = () => ir(`/novo${ultimo.current ? `?canal=${ultimo.current}` : ''}`)
  const trocarTema = () => {
    const proximo: Tema = tema === 'sistema' ? 'claro' : tema === 'claro' ? 'escuro' : 'sistema'
    escolherTema(proximo)
    setTema(proximo)
  }
  const janela = {
    alternarNav: () => setNav((v) => !v),
    alternarCtx: () => setCtx((v) => !v),
    buscar: () => setAberto('busca'),
    semLogin,
  }

  useEffect(() => {
    // Em tela estreita, navegar fecha o que cobre a leitura.
    if (!MEDIO.matches) setNav(false)
    if (!LARGO.matches) setCtx(false)
    if (primeiro === 'novidades') ir('/', true)
    else if (!documento && !doEndereco && primeiro) document.title = 'Lastro'
  }, [caminho])
  useEffect(() => {
    const mudou = () => {
      setNav(MEDIO.matches)
      setCtx(LARGO.matches)
    }
    LARGO.addEventListener('change', mudou)
    MEDIO.addEventListener('change', mudou)
    return () => {
      LARGO.removeEventListener('change', mudou)
      MEDIO.removeEventListener('change', mudou)
    }
  }, [])
  const acoes = useRef({ nova, janela })
  acoes.current = { nova, janela }
  useEffect(() => {
    const tecla = (e: KeyboardEvent) => {
      const alvo = e.target as HTMLElement
      if (e.defaultPrevented || document.querySelector('dialog[open]')) return
      if (alvo.closest('input, textarea, select, [contenteditable]')) return
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        return setAberto('busca')
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const t = e.key.toLowerCase()
      if (e.key === 'Escape') {
        document.querySelector<HTMLElement>('[aria-label="Fechar painel"]')?.click()
        if (!LARGO.matches) setCtx(false)
        if (!MEDIO.matches) setNav(false)
        return
      }
      if (t === 'c') acoes.current.nova()
      else if (t === '[') acoes.current.janela.alternarNav()
      else if (t === ']') acoes.current.janela.alternarCtx()
      else if (t === '?') setAberto('atalhos')
      else if (t === '/') setAberto('busca')
      else if (t === 'j' || t === 'k') {
        // Num índice, anda pelas linhas; numa página, vai à vizinha.
        const linhas = [...document.querySelectorAll<HTMLElement>('.leitura [data-linha]')]
        if (linhas.length) {
          const i = linhas.indexOf(document.activeElement as HTMLElement)
          linhas[i < 0 ? 0 : Math.min(Math.max(i + (t === 'j' ? 1 : -1), 0), linhas.length - 1)].focus()
        } else document.querySelector<HTMLElement>(`.cabecalho [aria-keyshortcuts="${t}"]`)?.click()
      } else if (t === 'e' || t === 'h' || t === 'd') document.querySelector<HTMLElement>(`.cabecalho [aria-keyshortcuts="${t}"]`)?.click()
      else return
      e.preventDefault()
    }
    addEventListener('keydown', tecla)
    return () => removeEventListener('keydown', tecla)
  }, [])

  const acoesDaBusca: Acao[] = [
    { nome: 'Nova página', icone: 'nova', fazer: nova },
    { nome: 'Ir para o Início', icone: 'inicio', fazer: () => ir('/') },
    { nome: 'Ir para Segredos', icone: 'segredos', fazer: () => ir('/segredos') },
    { nome: 'Ir para Pessoas e acesso', icone: 'pessoas', fazer: () => ir('/pessoas') },
    ...(eu.poderes.includes('auditoria') ? [{ nome: 'Ir para Registros', icone: 'registros', fazer: () => ir('/registros') } as Acao] : []),
    { nome: 'Ir para Configurações', icone: 'editar', fazer: () => ir('/configuracoes') },
    { nome: 'Trocar tema', icone: 'tema', fazer: trocarTema },
    { nome: 'Lista de atalhos', icone: 'teclado', fazer: () => setAberto('atalhos') },
  ]

  const canalDaTela = acharCanal(categorias, doEndereco)
  const admin = canalDaTela && canalDaTela.canal.nivel >= 3 && (
    <>
      {canalDaTela.grupo.espaco === 'humano' && <button type="button" onClick={() => setAcesso(canalDaTela)}>Quem acessa</button>}
      <button type="button" onClick={() => setAdministrar(canalDaTela)}>Editar canal</button>
    </>
  )
  const salvo = (para: string) => (r: Salvo) => setResposta({ caminho: para, r })

  const outra = (conteudo: React.ReactNode) => (
    <Tela>
      <div className="miolo outras">{conteudo}</div>
    </Tela>
  )
  let tela
  if (!primeiro || primeiro === 'novidades') tela = <Inicio />
  else if (doEndereco !== undefined) tela = <Canal key={doEndereco} id={doEndereco} admin={admin} />
  else if (documento) {
    tela = (
      <Pagina
        key={documento}
        id={documento}
        modo={(acao as Modo) ?? 'ler'}
        de={Number(busca.get('de')) || 0}
        ate={Number(busca.get('ate')) || 0}
        citada={Number(busca.get('v')) || 0}
        resposta={resposta?.caminho === documento ? resposta.r : undefined}
        salvo={salvo(documento)}
        aoAbrir={setPagina}
      />
    )
  } else if (primeiro === 'segredos') tela = outra(<Segredos />)
  else if (primeiro === 'pessoas') tela = outra(<Gente />)
  else if (primeiro === 'configuracoes') tela = outra(<Configuracoes />)
  else if (primeiro === 'registros' && eu.poderes.includes('auditoria')) tela = outra(<Registros />)
  else if (primeiro === 'novo') {
    tela = (
      <Nova
        titulo={busca.get('titulo') ?? ''}
        canal={Number(busca.get('canal')) || ultimo.current || primeiroCanal?.id}
        salvo={(r) => {
          salvo(String(r.id))(r)
          ir(`/documentos/${r.id}`)
        }}
      />
    )
  } else tela = outra(<><h1>Não encontrado</h1><p><Link para="/">Ir para o início</Link></p></>)

  const podeOrganizar = eu.poderes.includes('canais') || eu.poderes.includes('espaco_ia') || categorias.some((g) => g.nivel >= 3)
  const pe = (para: string, icone: NomeDeIcone, rotulo: string) => (
    <Link para={para} aria-current={caminho === para || (para !== '/' && caminho.startsWith(para)) ? 'page' : undefined}>
      <Icone n={icone} /> {rotulo}
    </Link>
  )

  return (
    <Janela value={janela}>
      <div className="casca" data-nav={nav} data-ctx={documento ? ctx : undefined} style={{ '--larg-nav': `${largura}px` } as React.CSSProperties}>
        <nav className="nav" aria-label="Canais e seções">
          <div className="nav-marca"><Calado texto="LASTRO" /></div>
          <div className="nav-topo">
            <button type="button" className="buscar" aria-keyshortcuts="Control+K" aria-label="Buscar" onClick={() => setAberto('busca')}>
              <Icone n="buscar" /> Buscar <span className="tecla" aria-hidden="true">Ctrl K</span>
            </button>
            <button type="button" className="plano so-icone" aria-label="Nova página" title="Nova página (C)" aria-keyshortcuts="c" onClick={nova}>
              <Icone n="nova" />
            </button>
            <button type="button" className="plano so-icone so-estreito" aria-label="Fechar navegação" onClick={janela.alternarNav}>
              <Icone n="fechar" />
            </button>
          </div>
          {podeOrganizar && (
            <div className="nav-criar">
              <button type="button" aria-label="Novo grupo" onClick={() => setAdministrar({ novo: 'grupo' })}><Icone n="nova" /> Grupo</button>
              {categorias.some((g) => g.nivel >= 3 && !g.arquivada_em) && (
                <button type="button" aria-label="Novo canal" onClick={() => setAdministrar({ novo: 'canal', escolher: true, grupo: canalDaTela?.grupo })}><Icone n="nova" /> Canal</button>
              )}
              {eu.admin && eu.poderes.includes('espaco_ia') && (
                <button type="button" onClick={() => setAberto('importar')}>Importar livro</button>
              )}
            </div>
          )}
          <div className="nav-corpo">
            <Arvore canalAtual={doEndereco ?? (pagina?.id === documento ? pagina?.canal : undefined)} />
          </div>
          <div className="nav-pe">
            {pe('/', 'inicio', 'Início')}
            {pe('/segredos', 'segredos', 'Segredos')}
            <button type="button" className="so-celular" aria-expanded={sistema} aria-controls="nav-sistema" onClick={() => setSistema(!sistema)}>
              <span className="seta"><Icone n="seta" /></span> Sistema
            </button>
            <div id="nav-sistema" className="nav-sistema" data-aberto={sistema}>
              {pe('/pessoas', 'pessoas', 'Pessoas e acesso')}
              {eu.poderes.includes('auditoria') && pe('/registros', 'registros', 'Registros')}
              {pe('/configuracoes', 'chave', 'Configurações')}
              {podeOrganizar && (
                <button type="button" onClick={() => setAberto('organizar')}>
                  <Icone n="editar" /> Organizar
                </button>
              )}
            </div>
            <div className="conta">
              <span>
                {eu.login}
                {eu.tipo === 'local' && ' · conta local'}
              </span>
              {(
                [
                  [`Tema ${NOMES_DE_TEMA[tema]}`, 'tema', trocarTema],
                  ['Atalhos', 'teclado', () => setAberto('atalhos')],
                  ...(eu.tipo === 'local' ? [['Trocar senha', 'chave', () => setAberto('senha')] as const] : []),
                  ['Sair', 'sair', sair],
                ] as const
              ).map(([rotulo, icone, fazer]) => (
                <button type="button" key={icone} className="plano so-icone" aria-label={rotulo} title={rotulo} onClick={fazer}>
                  <Icone n={icone} />
                </button>
              ))}
            </div>
          </div>
          <Divisor classe="divisor-nav" rotulo="Largura da navegação" valor={largura} min={220} max={360} sinal={1} mudar={setLargura} />
        </nav>
        {tela}
        {aberto === 'busca' && <Busca acoes={acoesDaBusca} fechar={() => setAberto(undefined)} />}
        {aberto === 'organizar' && <Organizar fechar={() => setAberto(undefined)} administrar={setAdministrar} />}
        {aberto === 'importar' && <Importar fechar={() => setAberto(undefined)} />}
        {aberto === 'senha' && <TrocarSenha fechar={() => setAberto(undefined)} />}
        {aberto === 'atalhos' && (
          <Dialogo titulo="Atalhos de teclado" fechar={() => setAberto(undefined)}>
            <div className="atalhos">
              <dl>
                {ATALHOS.map(([t, o]) => (
                  <div key={t} style={{ display: 'contents' }}>
                    <dt><span className="tecla">{t}</span></dt>
                    <dd>{o}</dd>
                  </div>
                ))}
              </dl>
              <p className="discreto">Nunca valem dentro de um campo de texto.</p>
              <button type="button" onClick={() => setAberto(undefined)}>Fechar</button>
            </div>
          </Dialogo>
        )}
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
    </Janela>
  )
}

/** Nova página, no canal aberto ou no escolhido. Também é o destino de um `[[link]]` sem página. */
function Nova({ titulo, canal, salvo }: { titulo: string; canal?: number; salvo: (r: Salvo) => void }) {
  const { categorias } = useContext(App)
  const achado = acharCanal(categorias, canal)
  const espaco = achado?.grupo.espaco ?? 'humano'
  if (!canal || !achado) return <Tela><div className="miolo"><p role="status">Nenhum canal para criar uma página.</p></div></Tela>
  // Um rascunho por título: trocar o canal leva o texto junto.
  const chave = `novo:${titulo}`
  const voltar = () => ir(enderecoDo(achado.canal))
  return (
    <Tela ramo={espaco}>
      <header className="cabecalho">
        <h1>Nova página</h1>
        <p className="meta">
          <span className={`marca-ramo ramo-${espaco}`}>
            <Icone n={espaco} /> {ESPACOS[espaco]}
          </span>
          <span>{nomeDoGrupo(categorias, achado.grupo)} / {achado.canal.nome}</span>
        </p>
      </header>
      <div className="miolo">
        <label htmlFor="nova-canal">Canal</label>
        <select
          id="nova-canal"
          style={{ maxWidth: 'var(--medida-campos)' }}
          value={canal}
          onChange={(e) => ir(`/novo?canal=${e.target.value}${titulo ? `&titulo=${encodeURIComponent(titulo)}` : ''}`, true)}
        >
          {(['humano', 'ia'] as const).flatMap((e) => visiveis(categorias, e)).map((g) => (
            <optgroup key={g.id} label={`${g.espaco === 'ia' ? 'IA · ' : ''}${nomeDoGrupo(categorias, g)}`}>
              {g.canais.filter((c) => !c.arquivado_em).map((c) => <option key={c.id} value={c.id}>{c.nome}</option>)}
            </optgroup>
          ))}
        </select>
        <Editor key={chave} chave={chave} inicial={rascunhos.get(chave) ?? rascunhoDe(titulo, '', 0)} canalId={canal} salvo={salvo} fechar={voltar} />
      </div>
    </Tela>
  )
}
