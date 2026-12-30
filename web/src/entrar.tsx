import { useState } from 'react'
import { api, type Eu, explicar, ErroApi } from './api'
import { Aviso, Envio } from './comum'

export function Entrar({ ad, entrou }: { ad: boolean; entrou: (eu: Eu) => void }) {
  const [local, setLocal] = useState(!ad)
  const [erro, setErro] = useState<string>()
  const [enviando, setEnviando] = useState(false)
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        setEnviando(true)
        setErro(undefined)
        try {
          entrou(await api<Eu>('POST', local ? '/sessao/local' : '/sessao', Object.fromEntries(new FormData(e.currentTarget))))
        } catch (x) {
          // Não diz se o usuário existe.
          setErro(x instanceof ErroApi && x.status === 401 ? 'Usuário ou senha não conferem.' : explicar(x))
        }
        setEnviando(false)
      }}
    >
      <h1 className="marca">
        <img src="/icone.svg" alt="" width="24" height="24" />
        {local && ad ? 'Entrar com conta local' : 'Entrar no Lastro'}
      </h1>
      <label htmlFor="login">Usuário</label>
      <input id="login" name="login" autoComplete="username" autoCapitalize="none" required autoFocus />
      <label htmlFor="senha">Senha</label>
      <input id="senha" name="senha" type="password" autoComplete="current-password" required />
      {erro && <Aviso erro>{erro}</Aviso>}
      <div className="acoes">
        <Envio className="principal" ocupado={enviando} fazendo="Entrando…">Entrar</Envio>
        {ad && (
          <button type="button" className="ligacao" onClick={() => setLocal(!local)}>
            {local ? 'Entrar com conta do domínio' : 'Entrar com conta local'}
          </button>
        )}
      </div>
    </form>
  )
}
