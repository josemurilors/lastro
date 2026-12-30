import { useContext, useState } from 'react'
import { api } from './api'
import { Campo, Dialogo, nome, obrigatorio, type Regra, Situacao, useCampos, useDados } from './comum'
import { App } from './contexto'
import type { Equipe } from './equipes'
import { Marcar, PODERES, Salvar, useGravar } from './gravar'
import type { Pessoa } from './pessoas'

type Papel = { id: number; nome: string; poderes: string[]; fixo: boolean; usuarios: number[]; equipes: number[] }

export function Papeis() {
  const { versao, atualizar } = useContext(App)
  const papeis = useDados(() => api<{ itens: Papel[] }>('GET', '/papeis'), String(versao))
  const pessoas = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), String(versao))
  const equipes = useDados(() => api<{ itens: Equipe[] }>('GET', '/equipes'), String(versao))
  const [editando, setEditando] = useState<Papel | 'novo'>()
  if (!papeis.dados || !pessoas.dados || !equipes.dados)
    return <Situacao dados={undefined} erro={papeis.erro ?? pessoas.erro ?? equipes.erro} repetir={() => (papeis.recarregar(), pessoas.recarregar(), equipes.recarregar())} />
  const quem = (p: Papel) =>
    [...p.equipes.map((i) => `equipe ${equipes.dados!.itens.find((e) => e.id === i)?.nome}`), ...p.usuarios.map((i) => pessoas.dados!.itens.find((u) => u.id === i)?.nome)].join(', ') || 'ninguém'
  return (
    <>
      <p className="discreto">Cada item diz o que se pode fazer no Lastro e quem recebe. O acesso a canais se dá em cada canal.</p>
      <p><button type="button" onClick={() => setEditando('novo')}>Criar outro</button></p>
      <ul className="registros">
        {/* Membro é todo mundo que entra: não há o que mudar. */}
        {papeis.dados.itens.filter((p) => !(p.fixo && !p.poderes.length)).map((p) => (
          <li key={p.id} aria-label={p.nome}>
            <strong>{p.nome}</strong>
            <div className="discreto">{p.poderes.map((x) => PODERES[x] ?? x).join('; ') || 'nada além de entrar'}</div>
            <div className="discreto">Quem recebe: {quem(p)}</div>
            <div className="acoes"><button type="button" aria-label={`Escolher quem é ${p.nome}`} onClick={() => setEditando(p)}>Escolher quem</button></div>
          </li>
        ))}
      </ul>
      {editando && (
        <Editar
          papel={editando === 'novo' ? undefined : editando}
          pessoas={pessoas.dados.itens.filter((p) => p.ativo)}
          equipes={equipes.dados.itens}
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

const REGRAS: Record<string, Regra> = { nome: obrigatorio('Dê um nome. Ex.: Suporte', 100) }

function Editar({ papel, pessoas, equipes, fechar, feito }: { papel?: Papel; pessoas: Pessoa[]; equipes: Equipe[]; fechar: () => void; feito: () => void }) {
  const campos = useCampos(REGRAS)
  const [poderes, setPoderes] = useState(papel?.poderes ?? [])
  const [usuarios, setUsuarios] = useState(papel?.usuarios ?? [])
  const [dasEquipes, setDasEquipes] = useState(papel?.equipes ?? [])
  // O criado nesta tela: se a segunda gravação falhar, salvar de novo não cria outro.
  const [id, setId] = useState(papel?.id)
  const { gravar, ocupado, dialogos } = useGravar()
  return (
    <Dialogo titulo={papel ? papel.nome : 'Criar outro'} fechar={fechar}>
      <form
        noValidate
        onSubmit={(e) => {
          e.preventDefault()
          if (!papel?.fixo && !campos.conferir(e.currentTarget)) return
          const corpo = { nome: papel?.fixo ? papel.nome : new FormData(e.currentTarget).get('nome'), poderes }
          const dar = (quem: number) => void gravar('PUT', `/papeis/${quem}`, { ...corpo, usuarios, equipes: dasEquipes }, feito)
          if (id) dar(id)
          else void gravar<{ id: number }>('POST', '/papeis', corpo, (r) => (setId(r.id), dar(r.id)))
        }}
      >
        {!papel?.fixo && (
          <>
            <Campo campos={campos} rotulo="Nome" id="p-nome" name="nome" defaultValue={papel?.nome} autoComplete="off" autoFocus />
            <fieldset>
              <legend>O que pode fazer</legend>
              {Object.entries(PODERES).map(([v, t]) => (
                <label key={v} className="marcar">
                  <input type="checkbox" checked={poderes.includes(v)} onChange={(e) => setPoderes(e.target.checked ? [...poderes, v] : poderes.filter((p) => p !== v))} /> {t}
                </label>
              ))}
            </fieldset>
          </>
        )}
        <Marcar titulo="Pessoas" opcoes={pessoas.map((p) => ({ id: p.id, nome: nome(p), detalhe: p.login }))} marcados={usuarios} mudar={setUsuarios} />
        <Marcar titulo="Equipes" opcoes={equipes.map((q) => ({ id: q.id, nome: q.nome }))} marcados={dasEquipes} mudar={setDasEquipes} />
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar} />
      </form>
    </Dialogo>
  )
}
