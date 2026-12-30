import { useContext, useState } from 'react'
import { api } from './api'
import { Campo, obrigatorio, Situacao, type useCampos, useDados } from './comum'
import { App } from './contexto'
import type { Equipe } from './equipes'

/** Id da equipe escolhida ou o nome de uma nova; `''` enquanto não se escolhe. */
export type Quem = number | string

export const FALTA_EQUIPE = obrigatorio('Escolha a equipe.', 100)

/**
 * A equipe que poderá mostrar a senha: as da pessoa, para escolher (todas, na conta de emergência).
 * Só o Administrador digita o nome de uma que ainda não existe.
 */
export function EquipeDaSenha({ campos, id, name, rotulo, valor, mudar }: {
  campos: ReturnType<typeof useCampos>
  id: string
  name: string
  rotulo: string
  valor: Quem
  mudar: (v: Quem) => void
}) {
  const { eu } = useContext(App)
  const { dados, erro: falhou, recarregar } = useDados(() => api<{ itens: (Equipe & { minha: boolean })[] }>('GET', '/equipes'), 'senha')
  const [nova, setNova] = useState(typeof valor === 'string' && valor !== '')
  const opcoes = dados?.itens.filter((e) => eu.emergencia || e.minha) ?? []
  const erro = campos.erros[name]
  if (nova)
    return (
      <>
        <Campo campos={campos} rotulo="Nome da equipe nova" id={id} name={name} value={valor} autoComplete="off" autoFocus onChange={(e) => mudar(e.target.value)} />
        <p>
          <button type="button" className="ligacao" onClick={() => (setNova(false), mudar(''))}>Escolher uma que já existe</button>
        </p>
      </>
    )
  return (
    <>
      <label htmlFor={id}>{rotulo}</label>
      <select
        id={id}
        name={name}
        value={valor}
        aria-invalid={!!erro}
        aria-describedby={`${id}-nota`}
        onBlur={(e) => campos.sair(e.currentTarget)}
        onChange={(e) => {
          if (e.target.value === 'nova') {
            setNova(true)
            mudar('')
          } else mudar(e.target.value && Number(e.target.value))
        }}
      >
        <option value="">Escolha…</option>
        {opcoes.map((e) => <option key={e.id} value={e.id}>{e.nome}</option>)}
        {eu.admin && <option value="nova">Outra equipe (criar)…</option>}
      </select>
      {!!falhou && <Situacao dados={undefined} erro={falhou} repetir={recarregar} />}
      <p id={`${id}-nota`} className={erro ? 'nota-campo erro' : 'nota-campo'} aria-live="polite">
        {erro ?? (dados && !opcoes.length && !eu.admin ? 'Você não está em nenhuma equipe: peça a um Administrador.' : '')}
      </p>
    </>
  )
}
