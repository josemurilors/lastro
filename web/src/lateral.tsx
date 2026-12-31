import { type ReactNode, useContext, useEffect, useState } from 'react'
import { api, type Canal, type Categoria, type Espaco, type Item } from './api'
import type { Alvo } from './admin'
import { enderecoDo } from './canais'
import { Cadeado } from './canal'
import { Dialogo, Link, Situacao, useDados } from './comum'
import { App } from './contexto'
import { ir } from './rota'
import { TrocarSenha } from './senha'

export function Lateral({ espaco, trocarEspaco, canalAtual, caminho, sair, foi, administrar }: {
  espaco: Espaco
  trocarEspaco: (e: Espaco) => void
  canalAtual?: number
  caminho: string
  sair: () => void
  foi: () => void
  administrar: (a: Alvo) => void
}) {
  const { eu, categorias, versao } = useContext(App)
  const [q, setQ] = useState('')
  const [termo, setTermo] = useState('')
  const [trocando, setTrocando] = useState(false)
  useEffect(() => {
    const t = setTimeout(() => setTermo(q.trim()), 250)
    return () => clearTimeout(t)
  }, [q])

  const item = (para: string, conteudo: ReactNode, atual = caminho === para) => (
    <Link className="item" para={para} onClick={foi} aria-current={atual ? 'page' : undefined}>
      {conteudo}
    </Link>
  )
  const canal = (c: Canal) => (
    <li key={c.id}>
      {item(
        enderecoDo(c),
        <>
          {c.restrito ? <Cadeado /> : <span aria-hidden="true">#</span>} {c.nome}
          {c.arquivado_em && ' (arquivado)'}
        </>,
        c.id === canalAtual && !/^\/(novidades|segredos|pessoas|registros|ia$)/.test(caminho),
      )}
    </li>
  )
  const visiveis = (g: Categoria) => g.canais.filter((c) => !c.arquivado_em || c.nivel >= 3)
  const criaGrupo = eu.poderes.includes(espaco === 'ia' ? 'espaco_ia' : 'canais')

  return (
    <nav className="lateral" aria-label="Canais e seções">
      {eu.poderes.includes('espaco_ia') && (
        <div className="espacos" role="group" aria-label="Espaço">
          {(['humano', 'ia'] as const).map((e) => (
            <button key={e} type="button" aria-pressed={espaco === e} onClick={() => trocarEspaco(e)}>
              {e === 'ia' ? 'IA' : 'Humanos'}
            </button>
          ))}
        </div>
      )}
      <label htmlFor="busca" className="so-leitor">Buscar</label>
      <input id="busca" type="search" placeholder="Buscar ( / )" value={q} onChange={(e) => setQ(e.target.value)} />
      {termo ? (
        <Achados termo={termo} versao={versao} item={item} />
      ) : (
        <>
          {item('/novidades', 'Novidades')}
          {categorias.filter((g) => g.espaco === espaco && (!g.arquivada_em || g.nivel >= 3)).map((g) => (
            <div className="grupo" key={g.id}>
              <details open>
                <summary>
                  {g.nome}
                  {g.grupo_leitura && <> <Cadeado /></>}
                </summary>
                <ul>{visiveis(g).map(canal)}</ul>
              </details>
              {g.nivel >= 3 && (
                <span className="grupo-acoes">
                  <button type="button" aria-label={`Novo canal em ${g.nome}`} onClick={() => administrar({ novo: 'canal', grupo: g })}>+</button>
                  <button type="button" aria-label={`Editar o grupo ${g.nome}`} onClick={() => administrar({ grupo: g })}>⋯</button>
                </span>
              )}
            </div>
          ))}
          {criaGrupo && <button type="button" className="ligacao" onClick={() => administrar({ novo: 'grupo', espaco })}>+ Novo grupo</button>}
        </>
      )}
      <div className="rodape">
        {item('/segredos', 'Segredos')}
        {item('/pessoas', 'Pessoas')}
        {eu.poderes.includes('auditoria') && item('/registros', 'Registros')}
        <div className="etiqueta">{eu.login}{eu.tipo === 'local' && ' · conta local'}</div>
        {eu.tipo === 'local' && <button type="button" onClick={() => setTrocando(true)}>Trocar senha</button>}
        <button type="button" onClick={sair}>Sair</button>
        {trocando && <TrocarSenha fechar={() => setTrocando(false)} />}
      </div>
    </nav>
  )
}

function Achados({ termo, versao, item }: { termo: string; versao: number; item: (para: string, c: ReactNode) => ReactNode }) {
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Item[] }>('GET', `/documentos?q=${encodeURIComponent(termo)}`), `${termo} ${versao}`)
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  return (
    <section aria-label="Resultado da busca">
      {dados.itens.length ? (
        <ul>
          {dados.itens.map((d) => (
            <li key={d.id}>{item(`/documentos/${d.id}`, `${d.titulo}${d.arquivado_em ? ' (arquivado)' : ''}${d.espaco === 'ia' ? ' · IA' : ''}`)}</li>
          ))}
        </ul>
      ) : (
        <p className="discreto" role="status">Nada achado.</p>
      )}
    </section>
  )
}

/** `Ctrl+K`: troca de canal pelo nome. */
export function TrocaRapida({ fechar, foi }: { fechar: () => void; foi: () => void }) {
  const { categorias } = useContext(App)
  const [q, setQ] = useState('')
  const achados = categorias
    .flatMap((g) => g.canais.filter((c) => !c.arquivado_em).map((c) => ({ g, c })))
    .filter(({ g, c }) => `${c.nome} ${g.nome}`.toLowerCase().includes(q.trim().toLowerCase()))
    .slice(0, 8)
  const abrir = (c: Canal) => {
    fechar()
    foi()
    ir(enderecoDo(c))
  }
  return (
    <Dialogo titulo="Ir para o canal" fechar={fechar}>
      <form onSubmit={(e) => (e.preventDefault(), achados[0] && abrir(achados[0].c))}>
        <label htmlFor="troca" className="so-leitor">Nome do canal</label>
        <input id="troca" value={q} onChange={(e) => setQ(e.target.value)} autoFocus autoComplete="off" />
      </form>
      <ul className="lista-troca">
        {achados.map(({ g, c }) => (
          <li key={c.id}>
            <button type="button" onClick={() => abrir(c)}># {c.nome} <span className="discreto">{g.nome}{g.espaco === 'ia' && ' · IA'}</span></button>
          </li>
        ))}
      </ul>
      {!achados.length && <p role="status">Nenhum canal com esse nome.</p>}
    </Dialogo>
  )
}
