import { useContext, useEffect, useState } from 'react'
import { api, type Informacao, type Salvo } from './api'
import { ESPACOS } from './arvore'
import { acharCanal, nomeDoGrupo, quemVe, requisitos } from './canais'
import { Aviso, Link, nome, Relativo, Situacao, useDados } from './comum'
import { App } from './contexto'
import { Cadeado, Icone } from './icones'
import { ir } from './rota'
import { Tela } from './tela'

export const TIPOS: Record<string, string> = { registro: 'Registro', doc: 'Documento', runbook: 'Runbook' }

export function AvisoDeSenha({ r }: { r: Salvo }) {
  const achadas = r.segredos.reduce((n, s) => n + s.encontrada_em.length, 0)
  const fracas = r.segredos.filter((s) => !s.protegida).length
  if (!achadas && !fracas) return null
  return (
    <Aviso>
      {achadas > 0 && <>A senha guardada já estava escrita em outro lugar. Veja em <Link para="/segredos">Segredos</Link> e troque-a no equipamento. </>}
      {fracas > 0 && <>Senha curta ou simples: o filtro não vai barrar se alguém a escrever num texto.</>}
    </Aviso>
  )
}

/** Todas as páginas do canal. A rota entrega 100 por vez, das mais novas para as mais antigas. */
async function todas(id: number) {
  let lista: Informacao[] = []
  for (;;) {
    const p = await api<{ itens: Informacao[]; mais: boolean }>('GET', `/canais/${id}/informacoes?limite=100${lista.length ? `&antes=${lista[0].id}` : ''}`)
    lista = [...p.itens, ...lista]
    if (!p.mais) return lista
  }
}

const COLUNAS = [
  ['titulo', 'Título'],
  ['tipo', 'Tipo'],
  ['estado', 'Estado'],
  ['quem', 'Alterado por'],
  ['quando', 'Quando'],
  ['versao', 'Versão'],
] as const
type Coluna = (typeof COLUNAS)[number][0]

/** O canal é um índice das páginas em tabela. */
export function Canal({ id, admin }: { id: number; admin: React.ReactNode }) {
  const { categorias, versao } = useContext(App)
  const achado = acharCanal(categorias, id)
  const { dados: lista, erro, recarregar } = useDados(() => todas(id), `${id} ${versao}`)
  const [q, setQ] = useState('')
  const [tipo, setTipo] = useState('')
  const [estado, setEstado] = useState('')
  const [ordem, setOrdem] = useState<{ por: Coluna; sobe: boolean }>({ por: 'quando', sobe: false })

  useEffect(() => {
    // shortcut: a rota traz o conteúdo junto; acima de 100 páginas não atualiza sozinho.
    if ((lista?.length ?? 0) > 100) return
    const relogio = setInterval(() => document.visibilityState === 'visible' && recarregar(), 15_000)
    return () => clearInterval(relogio)
  }, [lista?.length, recarregar])
  useEffect(() => {
    if (achado) document.title = `${achado.canal.nome} · Lastro`
  }, [achado?.canal.nome])

  if (!achado)
    return (
      <Tela>
        <div className="miolo">
          <p role="status">Canal não encontrado.</p>
        </div>
      </Tela>
    )
  const { grupo, canal } = achado
  const daIa = grupo.espaco === 'ia'
  const reqs = requisitos(grupo.grupo_leitura, canal.grupo_leitura)
  const arquivado = !!(canal.arquivado_em || grupo.arquivada_em)

  const linhas = (lista ?? []).map((i) => ({
    id: i.id,
    titulo: i.titulo,
    tipo: TIPOS[i.tipo] ?? i.tipo,
    estado: [daIa ? 'Não revisado' : 'Vigente', ...(canal.restrito ? ['Restrito'] : [])].join(' · '),
    quem: nome(i.editor),
    quando: i.atualizado_em,
    versao: i.numero,
  }))
  const tipos = [...new Set(linhas.map((l) => l.tipo))].sort()
  const estados = [...new Set(linhas.flatMap((l) => l.estado.split(' · ')))].sort()
  const vistas = linhas
    .filter((l) => l.titulo.toLowerCase().includes(q.trim().toLowerCase()) && (!tipo || l.tipo === tipo) && (!estado || l.estado.includes(estado)))
    .sort((a, b) => {
      const [x, y] = [a[ordem.por], b[ordem.por]]
      return (typeof x === 'number' ? x - (y as number) : x.localeCompare(y as string, 'pt-BR')) * (ordem.sobe ? 1 : -1)
    })

  return (
    <Tela ramo={grupo.espaco}>
      <header className="cabecalho">
        <nav aria-label="Caminho">
          <ol className="caminho">
            <li className={`marca-ramo ramo-${grupo.espaco}`}>
              <Icone n={grupo.espaco} /> {ESPACOS[grupo.espaco]}
            </li>
            <li>{nomeDoGrupo(categorias, grupo)}</li>
          </ol>
        </nav>
        <h1>
          {canal.restrito && <Cadeado />} {canal.nome}
        </h1>
        <p className="meta">
          <span>{daIa ? 'só quem cuida do espaço IA' : quemVe(reqs)}</span>
          {arquivado && <b>Canal arquivado</b>}
        </p>
        <div className="acoes">
          {admin}
          {!arquivado && (
            <button type="button" className="principal" aria-keyshortcuts="c" title="Nova página (C)" onClick={() => ir(`/novo?canal=${id}`)}>
              Nova página
            </button>
          )}
        </div>
      </header>
      <div className="miolo">
        {!lista ? (
          <Situacao dados={lista} erro={erro} repetir={recarregar} />
        ) : (
          <>
            {erro && <Situacao dados={lista} erro={erro} repetir={recarregar} />}
            <div className="filtros" role="search" aria-label="Filtrar o índice">
              <label>
                Filtrar por título
                <input type="search" value={q} onChange={(e) => setQ(e.target.value)} />
              </label>
              <label>
                Tipo
                <select value={tipo} onChange={(e) => setTipo(e.target.value)}>
                  <option value="">Todos</option>
                  {tipos.map((t) => <option key={t}>{t}</option>)}
                </select>
              </label>
              <label>
                Estado
                <select value={estado} onChange={(e) => setEstado(e.target.value)}>
                  <option value="">Todos</option>
                  {estados.map((t) => <option key={t}>{t}</option>)}
                </select>
              </label>
              <p role="status">{vistas.length === 1 ? '1 página' : `${vistas.length} páginas`}</p>
            </div>
            <table className="tabela linhas empilha ordenavel">
              <caption className="so-leitor">Páginas de {canal.nome}</caption>
              <thead>
                <tr>
                  {COLUNAS.map(([c, rotulo]) => (
                    <th key={c} scope="col" aria-sort={ordem.por === c ? (ordem.sobe ? 'ascending' : 'descending') : undefined}>
                      <button type="button" onClick={() => setOrdem({ por: c, sobe: ordem.por === c ? !ordem.sobe : c !== 'quando' && c !== 'versao' })}>
                        {rotulo}
                        {ordem.por === c && <Icone n={ordem.sobe ? 'acima' : 'abaixo'} />}
                      </button>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {vistas.map((l) => (
                  <tr key={l.id}>
                    <td>
                      <Link className="titulo-linha" data-linha para={`/documentos/${l.id}`}>{l.titulo}</Link>
                    </td>
                    <td>{l.tipo}</td>
                    <td>{l.estado}</td>
                    <td>{l.quem}</td>
                    <td className="quando"><Relativo em={l.quando} /></td>
                    <td className="mono">r{l.versao}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {!vistas.length && <p className="vazio">{lista.length ? 'Nenhuma página com esses filtros.' : 'Nada neste canal ainda.'}</p>}
          </>
        )}
      </div>
    </Tela>
  )
}
