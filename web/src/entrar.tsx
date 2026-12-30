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
          entrou(await api<Eu>('POST', local ? '/sessao/local' : '/sessao', { login: e.currentTarget.login.value, senha: e.currentTarget.senha.value }))
        } catch (x) {
          // Não diz se o usuário existe.
          setErro(x instanceof ErroApi && x.status === 401 ? 'Usuário ou senha não conferem.' : explicar(x))
        }
        setEnviando(false)
      }}
    >
      <h1 className="marca">
        <img src="/icone.svg" alt="" width="24" height="24" />
        Entrar no Lastro
      </h1>
      {ad && (
        <fieldset>
          <legend>Tipo de conta</legend>
          <label className="marcar"><input type="radio" name="tipo" checked={!local} onChange={() => setLocal(false)} /> Rede</label>
          <label className="marcar"><input type="radio" name="tipo" checked={local} onChange={() => setLocal(true)} /> Conta local</label>
        </fieldset>
      )}
      <label htmlFor="login">Usuário</label>
      <input id="login" name="login" autoComplete="username" autoCapitalize="none" required autoFocus />
      <label htmlFor="senha">Senha</label>
      <input id="senha" name="senha" type="password" autoComplete="current-password" required />
      {erro && <Aviso erro>{erro}</Aviso>}
      <div className="acoes">
        <Envio className="principal" ocupado={enviando} fazendo="Entrando…">Entrar</Envio>
      </div>
    </form>
  )
}
