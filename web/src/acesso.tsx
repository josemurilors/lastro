import { useContext, useState } from 'react'
import { api, type Categoria, type Canal, type Autor } from './api'
import { Dialogo, nome, Situacao, useDados } from './comum'
import { paiDe } from './canais'
import { App } from './contexto'
import { NIVEIS, Salvar, useGravar } from './gravar'

/** O grupo de canais, ou um canal dele. */
export type Lugar = { grupo: Categoria; canal?: Canal }

type Linha = { usuario?: number; equipe?: number; todos?: boolean; nivel: number; nome?: string }
type Lista = { propria: boolean; itens: Linha[] }
type Pessoa = Autor & { id: number }

const chave = (l: Linha) => (l.todos ? 't' : l.usuario ? `p${l.usuario}` : `e${l.equipe}`)

export function QuemAcessa({ lugar, verGrupo, fechar }: { lugar: Lugar; verGrupo: () => void; fechar: () => void }) {
  const { categorias } = useContext(App)
  const { canal } = lugar
  // O acesso do subgrupo é o do grupo de cima.
  const grupo = paiDe(categorias, lugar.grupo) ?? lugar.grupo
  const rota = canal ? `/canais/${canal.id}/acessos` : `/categorias/${grupo.id}/acessos`
  const lista = useDados(() => api<Lista>('GET', rota), rota)
  const pessoas = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), '')
  const equipes = useDados(() => api<{ itens: { id: number; nome: string }[] }>('GET', '/equipes'), '')
  const titulo = canal ? `Quem acessa #${canal.nome}` : `Quem acessa o grupo ${grupo.nome}`
  return (
    <Dialogo titulo={titulo} fechar={fechar}>
      {lista.dados && pessoas.dados && equipes.dados ? (
        <Formulario key={rota} lugar={{ grupo, canal }} verGrupo={verGrupo} rota={rota} inicial={lista.dados} pessoas={pessoas.dados.itens.filter((p) => p.ativo)} equipes={equipes.dados.itens} fechar={fechar} />
      ) : (
        <Situacao dados={undefined} erro={lista.erro ?? pessoas.erro ?? equipes.erro} repetir={() => (lista.recarregar(), pessoas.recarregar(), equipes.recarregar())} />
      )}
    </Dialogo>
  )
}

function Formulario({ lugar: { grupo, canal }, verGrupo, rota, inicial, pessoas, equipes, fechar }: {
  lugar: Lugar
  verGrupo: () => void
  rota: string
  inicial: Lista
  pessoas: Pessoa[]
  equipes: { id: number; nome: string }[]
  fechar: () => void
}) {
  const { eu, atualizar } = useContext(App)
  const [escolher, setEscolher] = useState(!canal || inicial.propria)
  const [linhas, setLinhas] = useState(inicial.itens)
  const { gravar, ocupado, dialogos } = useGravar()

  const nomeDe = (l: Linha) => (l.todos ? 'Todos os que entram' : l.equipe ? `Equipe ${l.nome}` : l.nome)
  const usadas = new Set(linhas.map(chave))
  const opcoes: Linha[] = [
    { todos: true, nivel: 1 },
    ...equipes.map((e) => ({ equipe: e.id, nome: e.nome, nivel: 2 })),
    ...pessoas.map((p) => ({ usuario: p.id, nome: nome(p), nivel: 2 })),
  ].filter((o) => !usadas.has(chave(o)))

  function restringir(sim: boolean) {
    setEscolher(sim)
    // Quem restringe continua gerenciando; a conta de emergência não entra em lista.
    if (sim && !linhas.length && !eu.emergencia) setLinhas([{ usuario: eu.id, nome: eu.nome, nivel: 3 }])
  }

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        const itens = escolher ? linhas.map(({ usuario, equipe, todos, nivel }) => ({ usuario, equipe, todos, nivel })) : []
        void gravar('PUT', rota, { propria: escolher, itens }, () => {
          atualizar()
          fechar()
        })
      }}
    >
      {canal && (
        <fieldset>
          <legend>Quem acessa este canal</legend>
          <label className="marcar"><input type="radio" name="modo" checked={!escolher} onChange={() => restringir(false)} /> Os mesmos do grupo {grupo.nome}</label>
          <label className="marcar"><input type="radio" name="modo" checked={escolher} onChange={() => restringir(true)} /> Só quem eu escolher</label>
          <p className="discreto">
            {escolher ? `Quem estiver aqui também precisa acessar o grupo ${grupo.nome}: vale o menor nível dos dois.` : `Para dar acesso a alguém, mude quem acessa o grupo ${grupo.nome}.`}
          </p>
          {grupo.nivel >= 3 && <p><button type="button" onClick={verGrupo}>Quem acessa o grupo {grupo.nome}</button></p>}
        </fieldset>
      )}
      {escolher && (
        <>
          <ul className="registros">
            {linhas.map((l) => (
              <li key={chave(l)} className="linha-acesso">
                <span>{nomeDe(l)}</span>
                <select aria-label={`Nível de ${nomeDe(l)}`} value={l.nivel} onChange={(e) => setLinhas(linhas.map((x) => (x === l ? { ...x, nivel: Number(e.target.value) } : x)))}>
                  {[1, 2, 3].map((n) => <option key={n} value={n}>{NIVEIS[n]}</option>)}
                </select>
                <button type="button" aria-label={`Tirar ${nomeDe(l)}`} onClick={() => setLinhas(linhas.filter((x) => x !== l))}>Tirar</button>
              </li>
            ))}
          </ul>
          {!linhas.length && <p className="discreto">Ninguém ainda.</p>}
          <label htmlFor="a-somar">Dar acesso a</label>
          <select
            id="a-somar"
            value=""
            onChange={(e) => {
              const o = opcoes.find((x) => chave(x) === e.target.value)
              if (o) setLinhas([...linhas, o])
            }}
          >
            <option value="">Escolha uma pessoa ou equipe…</option>
            {opcoes.map((o) => <option key={chave(o)} value={chave(o)}>{nomeDe(o)}</option>)}
          </select>
          <p className="discreto">Ver: ler. Escrever: também criar e editar. Gerenciar: também mudar quem acessa.</p>
        </>
      )}
      {dialogos}
      <Salvar ocupado={ocupado} fechar={fechar} />
    </form>
  )
}
