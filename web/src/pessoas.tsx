import { useContext, useState } from 'react'
import { api, type Autor } from './api'
import { Aviso, Campo, Dialogo, Link, nome, obrigatorio, quando, type Regra, Situacao, useCampos, useDados } from './comum'
import { App } from './contexto'
import { Equipes } from './equipes'
import { Salvar, useGravar } from './gravar'
import { Papeis } from './papeis'
import { useRota } from './rota'

export type Pessoa = Autor & { id: number; tipo: 'local' | 'pessoa'; administrador?: boolean; desativado_em: string | null; segredos_revelados?: { id: string; rotulo: string }[] }

/** Pessoas, equipes e o que cada um pode fazer, num lugar só. */
export function Gente() {
  const { eu } = useContext(App)
  const aba = useRota().partes[1] ?? ''
  const abas = [['', 'Pessoas'], ['equipes', 'Equipes'], ...(eu.admin ? [['o-que-podem', 'O que podem fazer']] : [])]
  return (
    <>
      <h1>Pessoas</h1>
      <nav className="abas" aria-label="Pessoas e acesso">
        {abas.map(([v, t]) => (
          <Link key={v} para={v ? `/pessoas/${v}` : '/pessoas'} aria-current={aba === v ? 'page' : undefined}>{t}</Link>
        ))}
      </nav>
      {aba === 'equipes' ? <Equipes /> : aba === 'o-que-podem' && eu.admin ? <Papeis /> : <Pessoas />}
    </>
  )
}

function Pessoas() {
  const { eu, versao, atualizar } = useContext(App)
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), String(versao))
  const [q, setQ] = useState('')
  const [origem, setOrigem] = useState('')
  const [criando, setCriando] = useState(false)
  const [senha, setSenha] = useState<{ login: string; senha: string }>()
  const [refazer, setRefazer] = useState<Pessoa>()
  const { gravar, ocupado, dialogos } = useGravar()
  const podeCriar = eu.poderes.includes('pessoas')
  const vistas = dados?.itens.filter((p) => (!origem || p.tipo === origem) && `${p.nome} ${p.login}`.toLowerCase().includes(q.toLowerCase()))

  return (
    <>
      {podeCriar && <p><button type="button" className="principal" onClick={() => setCriando(true)}>Criar conta</button></p>}
      <div className="filtros">
        <label>Procurar <input type="search" value={q} onChange={(e) => setQ(e.target.value)} /></label>
        <label>
          Conta
          <select value={origem} onChange={(e) => setOrigem(e.target.value)}>
            <option value="">Todas</option>
            <option value="local">Local</option>
            <option value="pessoa">Rede</option>
          </select>
        </label>
      </div>
      {dialogos}
      {!vistas ? (
        <Situacao dados={dados} erro={erro} repetir={recarregar} />
      ) : !vistas.length ? (
        <p className="discreto">{dados!.itens.length ? 'Ninguém com esse filtro.' : 'Nenhuma pessoa ainda.'}</p>
      ) : (
        <ul className="registros">
          {vistas.map((p) => (
            <li key={p.id} aria-label={p.nome}>
              <strong>{nome(p)}</strong> <span className="mono">{p.login}</span>{' '}
              <span className="discreto">
                {p.tipo === 'local' ? 'conta local' : 'rede'}
                {p.administrador && ' · administrador'}
                {!p.ativo && ` · desativada em ${p.desativado_em ? quando(p.desativado_em) : '?'}`}
              </span>
              {!!p.segredos_revelados?.length && <div>Trocar, porque viu: {p.segredos_revelados.map((s) => s.rotulo).join(', ')}</div>}
              {p.tipo === 'local' && p.id !== eu.id && (podeCriar || eu.admin) && (
                <div className="acoes">
                  {podeCriar && (
                    <button type="button" disabled={ocupado} aria-label={`${p.ativo ? 'Desativar' : 'Reativar'} ${p.nome}`} onClick={() => void gravar('PUT', `/contas/${p.id}/ativa`, { ativa: !p.ativo }, atualizar)}>
                      {p.ativo ? 'Desativar' : 'Reativar'}
                    </button>
                  )}
                  {eu.admin && p.ativo && <button type="button" aria-label={`Refazer a senha de ${p.nome}`} onClick={() => setRefazer(p)}>Refazer senha</button>}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {criando && (
        <NovaConta
          fechar={() => setCriando(false)}
          feito={(s) => {
            setCriando(false)
            setSenha(s)
            atualizar()
          }}
        />
      )}
      {refazer && (
        <Refazer
          p={refazer}
          fechar={() => setRefazer(undefined)}
          feito={(s) => {
            setRefazer(undefined)
            setSenha(s)
          }}
        />
      )}
      {senha && <SenhaInicial {...senha} fechar={() => setSenha(undefined)} />}
    </>
  )
}

type Gerada = (s: { login: string; senha: string }) => void

const REGRAS: Record<string, Regra> = {
  nome: obrigatorio('Diga o nome. Ex.: Maria Souza', 100),
  login: obrigatorio('Diga o usuário. Ex.: maria', 128),
}

function NovaConta({ fechar, feito }: { fechar: () => void; feito: Gerada }) {
  const campos = useCampos(REGRAS)
  const { gravar, ocupado, dialogos } = useGravar()
  return (
    <Dialogo titulo="Criar conta" fechar={fechar}>
      <form
        noValidate
        onSubmit={(e) => {
          e.preventDefault()
          if (!campos.conferir(e.currentTarget)) return
          const v = new FormData(e.currentTarget)
          const login = String(v.get('login')).trim()
          void gravar<{ senha_inicial: string }>('POST', '/contas', { nome: v.get('nome'), login }, (r) => feito({ login, senha: r.senha_inicial }))
        }}
      >
        <Campo campos={campos} rotulo="Nome" id="c-nome" name="nome" autoComplete="off" autoFocus />
        <Campo campos={campos} rotulo="Usuário" id="c-login" name="login" autoComplete="off" autoCapitalize="none" dica="É com ele que a pessoa entra." />
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar}>Criar conta</Salvar>
      </form>
    </Dialogo>
  )
}

function Refazer({ p, fechar, feito }: { p: Pessoa; fechar: () => void; feito: Gerada }) {
  const { gravar, ocupado, dialogos } = useGravar()
  return (
    <Dialogo titulo={`Refazer a senha de ${p.nome}`} fechar={fechar}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          void gravar<{ senha_inicial: string }>('POST', `/contas/${p.id}/senha`, {}, (r) => feito({ login: p.login, senha: r.senha_inicial }))
        }}
      >
        <p>A senha atual deixa de valer e a pessoa sai de onde estiver. Ela verá um aviso com o seu nome.</p>
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar}>Refazer senha</Salvar>
      </form>
    </Dialogo>
  )
}

/** Aparece uma vez: fechado o diálogo, o valor não existe mais em lugar nenhum da tela. */
function SenhaInicial({ login, senha, fechar }: { login: string; senha: string; fechar: () => void }) {
  const [copiada, setCopiada] = useState('')
  return (
    <Dialogo titulo="Senha inicial" fechar={fechar}>
      <p>Entregue à pessoa. Ela aparece só agora, vale 72 horas e só serve para escolher outra.</p>
      <dl className="sistema">
        <dt>Usuário</dt>
        <dd className="mono">{login}</dd>
        <dt>Senha inicial</dt>
        <dd className="mono"><output aria-label="senha inicial">{senha}</output></dd>
      </dl>
      {copiada && <Aviso>{copiada}</Aviso>}
      <div className="acoes">
        <button type="button" onClick={() => navigator.clipboard.writeText(senha).then(() => setCopiada('Copiada.'), () => setCopiada('Não deu para copiar; selecione o texto.'))}>Copiar senha</button>
        <button type="button" className="principal" onClick={fechar}>Já anotei</button>
      </div>
    </Dialogo>
  )
}
