import { useContext, useState } from 'react'
import { api, type Eu } from './api'
import { Entrada } from './calado'
import { Aviso, Link, quando, useDados } from './comum'
import { App } from './contexto'
import { FormSenha } from './senha'

/** Primeira entrada com a senha recebida: nada mais abre até escolher outra. */
export function PrimeiraSenha({ eu, feito, sair }: { eu: Eu; feito: () => void; sair: () => void }) {
  return (
    <Entrada>
      <div>
        <h1>Escolha sua senha</h1>
        {eu.senha_refeita_por && <Aviso>Sua senha foi refeita por {eu.senha_refeita_por}. Se você não pediu, avise um Administrador.</Aviso>}
        <p>Olá, {eu.nome}. A senha que você recebeu só serve para escolher outra, que só você saiba.</p>
        <FormSenha rotulo="Senha recebida" feito={feito} cancelar={sair} />
      </div>
    </Entrada>
  )
}

type Avisos = { itens: { seq: number; quando: string; texto: string }[]; sem_administrador_local: boolean }

/** O que a pessoa precisa saber sem procurar. */
export function AvisosDaConta() {
  const { eu, versao } = useContext(App)
  const { dados } = useDados(() => api<Avisos>('GET', '/avisos'), String(versao))
  const guardado = `avisos ${eu.id}`
  const [visto, setVisto] = useState(() => Number(localStorage.getItem(guardado)) || 0)
  const novos = dados?.itens.filter((i) => i.seq > visto) ?? []
  if (!novos.length && !dados?.sem_administrador_local) return null
  return (
    <div className="avisos">
      {dados?.sem_administrador_local && (
        <Aviso>
          Falta um Administrador com conta local. Em <Link para="/pessoas">Pessoas</Link>, crie uma conta e marque-a como
          Administrador; vale quando a pessoa escolher a própria senha.
        </Aviso>
      )}
      {!!novos.length && (
        <Aviso>
          <ul>{novos.map((i) => <li key={i.seq}>{i.texto} <span className="etiqueta">{quando(i.quando)}</span></li>)}</ul>
          <button
            type="button"
            onClick={() => {
              localStorage.setItem(guardado, String(novos[0].seq))
              setVisto(novos[0].seq)
            }}
          >
            Entendi
          </button>
        </Aviso>
      )}
    </div>
  )
}
