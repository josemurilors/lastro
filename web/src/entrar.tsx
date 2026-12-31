import { useState } from 'react'
import { api, type Eu, explicar, ErroApi } from './api'
import { Aviso, Campo, Envio, Falha, obrigatorio, type Regra, useCampos } from './comum'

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

const senhaNova: Regra = (v) => (v.length < 12 ? 'Use pelo menos 12 caracteres.' : undefined)

/** Instalação sem conta nenhuma: a primeira, já Administrador, e entra. */
export function CriarConta({ codigo, entrou }: { codigo: boolean; entrou: (eu: Eu) => void }) {
  const [falha, setFalha] = useState<unknown>()
  const [enviando, setEnviando] = useState(false)
  const campos = useCampos({
    nome: obrigatorio('Diga seu nome.', 100),
    login: obrigatorio('Escolha um nome de usuário.', 128),
    senha: senhaNova,
    ...(codigo ? { codigo: obrigatorio('Digite o código de instalação.', 100) } : {}),
  })
  return (
    <form
      noValidate
      onSubmit={async (e) => {
        e.preventDefault()
        const form = e.currentTarget
        if (!campos.conferir(form)) return
        setEnviando(true)
        setFalha(undefined)
        try {
          entrou(await api<Eu>('POST', '/primeiro-acesso', Object.fromEntries(new FormData(form))))
        } catch (x) {
          const campo = x instanceof ErroApi ? x.corpo.campo : undefined
          if (campo) campos.setErros({ [campo]: (x as ErroApi).message })
          else setFalha(x)
        }
        setEnviando(false)
      }}
    >
      <h1 className="marca">
        <img src="/icone.svg" alt="" width="24" height="24" />
        Criar sua conta
      </h1>
      <p>É a primeira conta do Lastro e pode tudo: criar pessoas, grupos e canais.</p>
      <Campo campos={campos} required rotulo="Nome" id="pa-nome" name="nome" autoComplete="name" autoFocus />
      <Campo campos={campos} required rotulo="Usuário" id="pa-login" name="login" autoComplete="username" autoCapitalize="none" dica="É com ele que você entra." />
      <Campo campos={campos} required rotulo="Senha" id="pa-senha" name="senha" type="password" autoComplete="new-password" dica="Mínimo de 12 caracteres" />
      {codigo && <Campo campos={campos} required rotulo="Código de instalação" id="pa-codigo" name="codigo" autoComplete="off" dica="Está em: docker compose logs api" />}
      {!!falha && <Falha erro={falha} />}
      <div className="acoes">
        <Envio className="principal" ocupado={enviando} fazendo="Criando…">Criar conta e entrar</Envio>
      </div>
    </form>
  )
}
