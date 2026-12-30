import { useContext, useState } from 'react'
import { api, ErroApi, explicar } from './api'
import { Aviso, Campo, Dialogo, nome, obrigatorio, type Regra, Situacao, useCampos, useDados } from './comum'
import { App } from './contexto'
import { Marcar, Salvar, useGravar } from './gravar'
import type { Pessoa } from './pessoas'

type Vinculo = { nome: string; pendente: boolean; local: string | null }
/** Membros e vínculos só vêm para quem administra pessoas ou responde pela equipe. */
export type Equipe = { id: number; nome: string; responsaveis: number[]; membros?: number[]; pelo_ad?: number[]; grupos_ad?: Vinculo[]; papeis?: string[] }

export function Equipes() {
  const { eu, ad, versao, atualizar } = useContext(App)
  const equipes = useDados(() => api<{ itens: Equipe[] }>('GET', '/equipes'), String(versao))
  const pessoas = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), String(versao))
  const [criando, setCriando] = useState(false)
  const [editando, setEditando] = useState<Equipe>()
  if (!equipes.dados || !pessoas.dados)
    return <Situacao dados={undefined} erro={equipes.erro ?? pessoas.erro} repetir={() => (equipes.recarregar(), pessoas.recarregar())} />
  const todas = pessoas.dados.itens
  const nomes = (ids: number[]) => ids.map((i) => todas.find((p) => p.id === i)).map((p) => (p ? nome(p) : '?')).join(', ') || 'ninguém'
  const podeEditar = (e: Equipe) => eu.admin || (e.responsaveis.includes(eu.id) && !e.papeis?.length)

  return (
    <>
      <p className="discreto">Uma equipe junta pessoas, para dar acesso a todas de uma vez.</p>
      {eu.poderes.includes('pessoas') && <p><button type="button" className="principal" onClick={() => setCriando(true)}>Criar equipe</button></p>}
      {!equipes.dados.itens.length && <p className="discreto">Nenhuma equipe ainda.</p>}
      <ul className="registros">
        {equipes.dados.itens.map((e) => (
          <li key={e.id} aria-label={e.nome}>
            <strong>{e.nome}</strong>
            <div className="discreto">Responde: {nomes(e.responsaveis)}</div>
            {e.membros && <div className="discreto">Na equipe: {nomes(e.membros)}</div>}
            {!!e.pelo_ad?.length && <div className="discreto">Pela rede: {nomes(e.pelo_ad)}</div>}
            {e.grupos_ad?.map((g) => (
              <div key={g.nome} className="discreto">Grupo da rede {g.nome}: {g.pendente ? 'pendente, ainda não dá acesso' : `confirmado (${g.local ?? 'local desconhecido'})`}</div>
            ))}
            {!!e.papeis?.length && <div className="discreto">Pode, por ser {e.papeis.join(', ')}</div>}
            {podeEditar(e) && <div className="acoes"><button type="button" aria-label={`Editar a equipe ${e.nome}`} onClick={() => setEditando(e)}>Editar</button></div>}
          </li>
        ))}
      </ul>
      {criando && (
        <Nova
          fechar={() => setCriando(false)}
          feito={() => {
            setCriando(false)
            atualizar()
          }}
        />
      )}
      {editando && (
        <Editar
          equipe={editando}
          pessoas={todas}
          admin={eu.admin}
          vinculos={ad && eu.admin}
          fechar={() => setEditando(undefined)}
          feito={() => {
            setEditando(undefined)
            atualizar()
          }}
        />
      )}
    </>
  )
}

const REGRAS: Record<string, Regra> = { nome: obrigatorio('Dê um nome. Ex.: Redes', 100) }

function Nova({ fechar, feito }: { fechar: () => void; feito: () => void }) {
  const campos = useCampos(REGRAS)
  const { gravar, ocupado, dialogos } = useGravar()
  return (
    <Dialogo titulo="Criar equipe" fechar={fechar}>
      <form
        noValidate
        onSubmit={(e) => {
          e.preventDefault()
          if (campos.conferir(e.currentTarget)) void gravar('POST', '/equipes', { nome: new FormData(e.currentTarget).get('nome') }, feito)
        }}
      >
        <Campo campos={campos} rotulo="Nome da equipe" id="e-nome" name="nome" autoComplete="off" autoFocus />
        <p className="discreto">Você fica responsável por ela e depois escolhe quem entra.</p>
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar}>Criar equipe</Salvar>
      </form>
    </Dialogo>
  )
}

function Editar({ equipe, pessoas, admin, vinculos, fechar, feito }: { equipe: Equipe; pessoas: Pessoa[]; admin: boolean; vinculos: boolean; fechar: () => void; feito: () => void }) {
  const [membros, setMembros] = useState(equipe.membros ?? [])
  const [responsaveis, setResponsaveis] = useState(equipe.responsaveis)
  const [grupos, setGrupos] = useState((equipe.grupos_ad ?? []).map((g) => g.nome))
  const [locais, setLocais] = useState<string[]>([])
  const [procurado, setProcurado] = useState('')
  const [achado, setAchado] = useState<{ nome: string; local: string }>()
  const [falha, setFalha] = useState('')
  const [novoNome, setNovoNome] = useState(equipe.nome)
  const [apagando, setApagando] = useState(false)
  const { gravar, ocupado, dialogos } = useGravar()
  const opcoes = pessoas.filter((p) => p.ativo || membros.includes(p.id)).map((p) => ({ id: p.id, nome: nome(p), detalhe: p.login }))
  const eAdmin = equipe.papeis?.includes('Administrador')

  async function procurar(grupo: string) {
    setFalha('')
    setAchado(undefined)
    try {
      const { local } = await api<{ local: string }>('GET', `/ad/grupos/${encodeURIComponent(grupo)}`)
      setAchado({ nome: grupo, local })
    } catch (e) {
      setFalha(e instanceof ErroApi && e.status === 404 ? 'Não há um grupo com esse nome na rede.' : explicar(e))
    }
  }

  return (
    <Dialogo titulo={`Equipe ${equipe.nome}`} fechar={fechar}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          void gravar('PUT', `/equipes/${equipe.id}`, { membros, responsaveis, ...(admin ? { nome: novoNome } : {}), ...(vinculos ? { grupos_ad: grupos, locais } : {}) }, feito)
        }}
      >
        {admin && (
          <>
            <label htmlFor="e-renomear">Nome</label>
            <input id="e-renomear" value={novoNome} maxLength={100} required onChange={(e) => setNovoNome(e.target.value)} autoComplete="off" />
          </>
        )}
        <Marcar titulo="Na equipe" opcoes={opcoes} marcados={membros} mudar={setMembros} />
        <Marcar titulo="Quem responde pela equipe" opcoes={opcoes} marcados={responsaveis} mudar={setResponsaveis} />
        <p className="discreto">Quem responde pode pôr e tirar pessoas, inclusive a si.</p>
        {vinculos && (
          <fieldset>
            <legend>Grupos da rede (AD)</legend>
            {eAdmin && <Aviso>Esta equipe é de Administradores: quem controla o grupo na rede controla o Lastro.</Aviso>}
            {grupos.map((g) => {
              const antes = equipe.grupos_ad?.find((v) => v.nome === g)
              const confirmado = antes && !antes.pendente
              return (
                <div key={g} className="linha-acesso">
                  <span>{g} <span className="discreto">{confirmado ? antes.local : locais.length && !antes ? 'será vinculado' : 'pendente'}</span></span>
                  {!confirmado && <button type="button" aria-label={`Conferir o grupo ${g}`} onClick={() => void procurar(g)}>Conferir</button>}
                  <button type="button" aria-label={`Desvincular ${g}`} onClick={() => setGrupos(grupos.filter((x) => x !== g))}>Desvincular</button>
                </div>
              )
            })}
            <label htmlFor="e-grupo">Vincular outro grupo</label>
            <div className="linha-acesso">
              <input id="e-grupo" value={procurado} onChange={(e) => setProcurado(e.target.value)} autoComplete="off" />
              <button type="button" disabled={!procurado.trim()} onClick={() => void procurar(procurado.trim())}>Procurar na rede</button>
            </div>
            {falha && <Aviso erro>{falha}</Aviso>}
            {achado && (
              <Aviso>
                Achei <strong>{achado.nome}</strong> em <span className="mono">{achado.local}</span>. É este?{' '}
                <button
                  type="button"
                  onClick={() => {
                    if (!grupos.includes(achado.nome)) setGrupos([...grupos, achado.nome])
                    setLocais([...locais, achado.local])
                    setProcurado('')
                    setAchado(undefined)
                  }}
                >
                  Sim, vincular este
                </button>
              </Aviso>
            )}
          </fieldset>
        )}
        {admin && !equipe.papeis?.length && (
          <p>
            {apagando ? (
              <>
                Apagar a equipe {equipe.nome}? Quem está nela não perde a conta.{' '}
                <button type="button" onClick={() => void gravar('DELETE', `/equipes/${equipe.id}`, {}, feito)}>Sim, apagar</button>{' '}
                <button type="button" onClick={() => setApagando(false)}>Não</button>
              </>
            ) : (
              <button type="button" className="ligacao" onClick={() => setApagando(true)}>Apagar equipe</button>
            )}
          </p>
        )}
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar} />
      </form>
    </Dialogo>
  )
}
