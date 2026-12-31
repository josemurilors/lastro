/** Configurações: o que as IAs podem, tokens e sessões abertas. */
import { useContext, useState } from 'react'
import { api, ErroApi } from './api'
import { Aviso, Campo, Dialogo, Envio, Falha, Link, obrigatorio, quando, type Regra, Situacao, useCampos, useDados } from './comum'
import { App } from './contexto'
import { Marcar, Salvar, useGravar } from './gravar'
import { useRota } from './rota'

export function Configuracoes() {
  const { eu } = useContext(App)
  const agentes = eu.poderes.includes('agentes')
  const aba = useRota().partes[1] ?? (agentes ? 'ia' : 'tokens')
  const abas = [...(agentes ? [['ia', 'IA']] : []), ['tokens', 'Tokens'], ['sessoes', 'Sessões']]
  return (
    <>
      <h1>Configurações</h1>
      <ExportarTudo />
      <nav className="abas" aria-label="Configurações">
        {abas.map(([v, t]) => (
          <Link key={v} para={`/configuracoes/${v}`} aria-current={aba === v ? 'page' : undefined}>{t}</Link>
        ))}
      </nav>
      {aba === 'ia' && agentes ? <Ia /> : aba === 'sessoes' ? <Sessoes /> : <Tokens />}
    </>
  )
}

/** Baixa o ZIP da sessão e mostra a falha na própria tela. */
function ExportarTudo() {
  const [erro, setErro] = useState<unknown>()
  const [baixando, setBaixando] = useState(false)

  async function baixar() {
    setErro(undefined)
    setBaixando(true)
    try {
      const resposta = await fetch('/api/exportar')
      if (!resposta.ok) {
        const dados = await resposta.json().catch(() => ({}))
        throw new ErroApi(resposta.status, dados)
      }
      const a = document.createElement('a')
      a.href = URL.createObjectURL(await resposta.blob())
      a.download = 'lastro.zip'
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 1000)
    } catch (e) {
      setErro(e)
    } finally {
      setBaixando(false)
    }
  }

  return (
    <p>
      <Envio type="button" ocupado={baixando} fazendo="Exportando…" onClick={() => void baixar()}>Exportar tudo</Envio>
      <span className="discreto"> Páginas puladas são listadas em avisos.txt.</span>
      {!!erro && <Falha erro={erro} />}
    </p>
  )
}

type Agente = { id: number; nome: string; ativa: boolean }
type DaIa = { le_humanos: boolean; escreve: boolean; paginas: number; restritos: { id: number; nome: string; marcado: boolean }[]; agentes: Agente[] }

function Ia() {
  const { versao, atualizar } = useContext(App)
  const { dados, erro, recarregar } = useDados(() => api<DaIa>('GET', '/ia'), String(versao))
  const { gravar, ocupado, dialogos } = useGravar(undefined, 'mudar o que as IAs podem')
  const [arquivando, setArquivando] = useState<Agente>()
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const marcados = dados.restritos.filter((c) => c.marcado).map((c) => c.id)
  const mudar = (m: Partial<{ le_humanos: boolean; escreve: boolean; canais: number[] }>) =>
    void gravar('PUT', '/ia/chaves', { le_humanos: dados.le_humanos, escreve: dados.escreve, canais: marcados, ...m }, atualizar)

  return (
    <>
      <label className="marcar">
        <input type="checkbox" checked={dados.le_humanos} disabled={ocupado} onChange={(e) => mudar({ le_humanos: e.target.checked })} />
        Permitir que a IA leia o espaço Humanos
      </label>
      <p className="discreto">Ao liberar um canal, quem usa uma IA com token pode ler o canal por ela.</p>
      {dados.le_humanos && (
        <>
          <p className="discreto" role="status">
            {dados.paginas} {dados.paginas === 1 ? 'página visível' : 'páginas visíveis'} para a IA. Senhas protegidas são ocultadas no texto.
          </p>
          {!!dados.restritos.length && (
            <details>
              <summary>Escolher canais restritos</summary>
              <Marcar titulo="Canais restritos que a IA lê" opcoes={dados.restritos} marcados={marcados} mudar={(canais) => mudar({ canais })} />
            </details>
          )}
        </>
      )}
      <label className="marcar">
        <input type="checkbox" checked={dados.escreve} disabled={ocupado} onChange={(e) => mudar({ escreve: e.target.checked })} />
        Permitir que a IA escreva no espaço IA
      </label>
      {dialogos}
      <h2>Identidades</h2>
      {!dados.agentes.length ? (
        <p className="discreto">Nenhuma IA ainda. Crie o token dela em <Link para="/configuracoes/tokens">Tokens</Link>.</p>
      ) : (
        <ul className="registros">
          {dados.agentes.map((a) => (
            <li key={a.id} aria-label={a.nome}>
              <strong>{a.nome}</strong> {!a.ativa && <span className="discreto">pausada</span>}
              <div className="acoes">
                <button type="button" disabled={ocupado} aria-label={`${a.ativa ? 'Pausar' : 'Retomar'} ${a.nome}`} onClick={() => void gravar('PUT', `/ia/${a.id}`, { ativa: !a.ativa }, atualizar)}>
                  {a.ativa ? 'Pausar' : 'Retomar'}
                </button>
                <button type="button" aria-label={`Arquivar o que ${a.nome} criou`} onClick={() => setArquivando(a)}>Arquivar o que criou</button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {arquivando && <Arquivar agente={arquivando} fechar={() => setArquivando(undefined)} />}
    </>
  )
}

function Arquivar({ agente, fechar }: { agente: Agente; fechar: () => void }) {
  const { atualizar } = useContext(App)
  const { gravar, ocupado, dialogos } = useGravar()
  const [feito, setFeito] = useState<{ paginas: number; canais: number; grupos: number }>()
  return (
    <Dialogo titulo={`Arquivar o que ${agente.nome} criou`} fechar={fechar}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          const corpo = Object.fromEntries(new FormData(e.currentTarget))
          void gravar<typeof feito>('POST', `/ia/${agente.id}/arquivar`, corpo, (r) => {
            setFeito(r)
            atualizar()
          })
        }}
      >
        <label htmlFor="arq-de">De</label>
        <input id="arq-de" name="de" type="date" required />
        <label htmlFor="arq-ate">Até</label>
        <input id="arq-ate" name="ate" type="date" required />
        {feito && <Aviso>Arquivadas: {feito.paginas} páginas, {feito.canais} canais, {feito.grupos} grupos.</Aviso>}
        {dialogos}
        <Salvar ocupado={ocupado} fechar={fechar}>Arquivar</Salvar>
      </form>
    </Dialogo>
  )
}

type Token = { id: number; nome: string; ia: number | null; escopos: string[]; criado_em: string; expira_em: string; usado_em: string | null; vencido: boolean }

const ESCOPOS = [['humanos:ler', 'Ler Humanos'], ['humanos:escrever', 'Escrever em Humanos'], ['ia:ler', 'Ler IA'], ['ia:escrever', 'Escrever em IA']]
const rotulo = (e: string) => ESCOPOS.find(([v]) => v === e)?.[1] ?? e

function Tokens() {
  const { versao, atualizar } = useContext(App)
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Token[]; agentes: boolean }>('GET', '/tokens'), String(versao))
  const [criando, setCriando] = useState<{ ia?: Token }>()
  const [novo, setNovo] = useState<string>()
  const [falha, setFalha] = useState<unknown>()
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const revogar = (id: number) => {
    setFalha(undefined)
    api('DELETE', `/tokens/${id}`).then(atualizar, setFalha)
  }
  return (
    <>
      <p><button type="button" className="principal" onClick={() => setCriando({})}>Criar token</button></p>
      {!!falha && <Falha erro={falha} />}
      {!dados.itens.length ? (
        <p className="discreto">Nenhum token.</p>
      ) : (
        <ul className="registros">
          {dados.itens.map((t) => (
            <li key={t.id} aria-label={t.nome}>
              <strong>{t.nome}</strong>{' '}
              <span className="discreto">
                {t.ia ? 'uma IA' : t.escopos.map(rotulo).join(', ')} · {t.vencido ? 'venceu' : 'vence'} em {quando(t.expira_em)} ·{' '}
                {t.usado_em ? `último uso ${quando(t.usado_em)}` : 'nunca usado'}
              </span>
              <div className="acoes">
                {t.ia && <button type="button" aria-label={`Trocar o token de ${t.nome}`} onClick={() => setCriando({ ia: t })}>Trocar</button>}
                <button type="button" aria-label={`Revogar ${t.nome}`} onClick={() => revogar(t.id)}>Revogar</button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {criando && (
        <NovoToken
          ia={criando.ia}
          agentes={dados.agentes}
          fechar={() => setCriando(undefined)}
          feito={(token) => {
            setCriando(undefined)
            setNovo(token)
            atualizar()
          }}
        />
      )}
      {novo && (
        <Dialogo titulo="Copie o token agora" fechar={() => setNovo(undefined)}>
          <p>Ele não aparece de novo. Use no cabeçalho <span className="mono">Authorization: Bearer</span>.</p>
          <p className="mono" style={{ overflowWrap: 'anywhere' }}>{novo}</p>
          <div className="acoes">
            <button type="button" className="principal" onClick={() => void navigator.clipboard.writeText(novo)}>Copiar</button>
            <button type="button" onClick={() => setNovo(undefined)}>Fechar</button>
          </div>
        </Dialogo>
      )}
    </>
  )
}

const REGRAS: Record<string, Regra> = { nome: obrigatorio('Dê um nome. Ex.: Obsidian', 100) }

function NovoToken({ ia, agentes, fechar, feito }: { ia?: Token; agentes: boolean; fechar: () => void; feito: (token: string) => void }) {
  const campos = useCampos(REGRAS)
  const { gravar, ocupado, dialogos } = useGravar(undefined, 'criar um token')
  const [quem, setQuem] = useState(ia ? 'ia' : 'programa')
  const [escopos, setEscopos] = useState(['humanos:ler'])
  return (
    <Dialogo titulo={ia ? `Trocar o token de ${ia.nome}` : 'Criar token'} fechar={fechar}>
      <form
        noValidate
        onSubmit={(e) => {
          e.preventDefault()
          if (!campos.conferir(e.currentTarget)) return
          const d = new FormData(e.currentTarget)
          const corpo = { nome: String(d.get('nome')), quem, escopos: quem === 'ia' ? [] : escopos, dias: Number(d.get('dias')), ia: ia?.ia }
          void gravar<{ token: string }>('POST', '/tokens', corpo, (r) => feito(r.token))
        }}
      >
        {agentes && !ia && (
          <fieldset>
            <legend>Quem vai usar?</legend>
            {[['programa', 'Um programa meu'], ['ia', 'Uma IA']].map(([v, t]) => (
              <label key={v} className="marcar">
                <input type="radio" name="quem" value={v} checked={quem === v} onChange={() => setQuem(v)} /> {t}
              </label>
            ))}
          </fieldset>
        )}
        <Campo campos={campos} rotulo="Nome" id="t-nome" name="nome" defaultValue={ia?.nome} maxLength={100} autoFocus autoComplete="off" />
        {quem === 'programa' && (
          <fieldset>
            <legend>O que ele pode, no máximo</legend>
            {ESCOPOS.map(([v, t]) => (
              <label key={v} className="marcar">
                <input type="checkbox" checked={escopos.includes(v)} onChange={(e) => setEscopos(e.target.checked ? [...escopos, v] : escopos.filter((x) => x !== v))} /> {t}
              </label>
            ))}
          </fieldset>
        )}
        <label htmlFor="t-dias">Validade</label>
        <select id="t-dias" name="dias" defaultValue="90">
          <option value="30">30 dias</option>
          <option value="90">90 dias</option>
          <option value="365">1 ano</option>
        </select>
        {dialogos}
        <div className="acoes">
          <Envio className="principal" ocupado={ocupado} fazendo="Criando…" disabled={quem === 'programa' && !escopos.length}>Criar</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}

type Aberta = { id: string; aparelho: string; entrou: number; usado: number; esta: boolean }

const instante = (ms: number) => quando(new Date(ms).toISOString())

function Sessoes() {
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Aberta[] }>('GET', '/sessoes'), '')
  const [falha, setFalha] = useState<unknown>()
  if (!dados) return <Situacao dados={dados} erro={erro} repetir={recarregar} />
  const encerrar = (rota: string) => {
    setFalha(undefined)
    api('DELETE', rota).then(recarregar, setFalha)
  }
  return (
    <>
      {dados.itens.length > 1 && <p><button type="button" onClick={() => encerrar('/sessoes')}>Encerrar todas as outras</button></p>}
      {!!falha && <Falha erro={falha} />}
      <ul className="registros">
        {dados.itens.map((s) => (
          <li key={s.id} aria-label={s.aparelho || 'aparelho desconhecido'}>
            <strong>{s.aparelho || 'Aparelho desconhecido'}</strong>{' '}
            <span className="discreto">entrou {instante(s.entrou)} · último uso {instante(s.usado)}{s.esta && ' · esta sessão'}</span>
            {!s.esta && (
              <div className="acoes">
                <button type="button" aria-label={`Encerrar a sessão de ${instante(s.entrou)}`} onClick={() => encerrar(`/sessoes/${s.id}`)}>Encerrar</button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </>
  )
}
