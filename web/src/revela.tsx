import { useContext, useState } from 'react'
import { api, type Segredo } from './api'
import { Dialogo, nome, Situacao, useDados } from './comum'
import { App } from './contexto'
import type { Equipe } from './equipes'
import { Marcar, Salvar, useGravar } from './gravar'
import type { Pessoa } from './pessoas'

type Lista = { usuarios: number[]; equipes: number[] }

/** Quem pode mostrar e trocar uma senha. */
export function QuemRevela({ s, fechar }: { s: Segredo; fechar: () => void }) {
  const lista = useDados(() => api<Lista>('GET', `/segredos/${s.id}/reveladores`), s.id)
  const pessoas = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), '')
  const equipes = useDados(() => api<{ itens: Equipe[] }>('GET', '/equipes'), '')
  return (
    <Dialogo titulo={`Quem revela ${s.rotulo}`} fechar={fechar}>
      {lista.dados && pessoas.dados && equipes.dados ? (
        <Formulario s={s} inicial={lista.dados} pessoas={pessoas.dados.itens.filter((p) => p.ativo)} equipes={equipes.dados.itens} fechar={fechar} />
      ) : (
        <Situacao dados={undefined} erro={lista.erro ?? pessoas.erro ?? equipes.erro} repetir={() => (lista.recarregar(), pessoas.recarregar(), equipes.recarregar())} />
      )}
    </Dialogo>
  )
}

function Formulario({ s, inicial, pessoas, equipes, fechar }: { s: Segredo; inicial: Lista; pessoas: Pessoa[]; equipes: Equipe[]; fechar: () => void }) {
  const { atualizar } = useContext(App)
  const [usuarios, setUsuarios] = useState(inicial.usuarios)
  const [dasEquipes, setDasEquipes] = useState(inicial.equipes)
  const { gravar, ocupado, dialogos } = useGravar()
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        const motivo = String(new FormData(e.currentTarget).get('motivo') ?? '')
        void gravar('PUT', `/segredos/${s.id}/reveladores`, { usuarios, equipes: dasEquipes, motivo }, () => {
          atualizar()
          fechar()
        })
      }}
    >
      <Marcar titulo="Pessoas" opcoes={pessoas.map((p) => ({ id: p.id, nome: nome(p), detalhe: p.login }))} marcados={usuarios} mudar={setUsuarios} />
      <Marcar titulo="Equipes" opcoes={equipes.map((q) => ({ id: q.id, nome: q.nome }))} marcados={dasEquipes} mudar={setDasEquipes} />
      <p className="discreto">Quem entrar depois numa equipe marcada também passa a revelar. Para revelar é preciso ainda ver o canal onde a senha nasceu.</p>
      {!s.responsavel && (
        <>
          <label htmlFor="q-motivo">Motivo (você não responde por esta senha)</label>
          <input id="q-motivo" name="motivo" required maxLength={1000} autoComplete="off" />
        </>
      )}
      {dialogos}
      <Salvar ocupado={ocupado} fechar={fechar} />
    </form>
  )
}
