import { useContext, useState } from 'react'
import { EquipeDaSenha, FALTA_EQUIPE, type Quem } from './equipe-senha'
import { api, ErroApi, type Guardado, type Item, type Segredo } from './api'
import { Aviso, Campo, Dialogo, Envio, Falha, Link, nome, obrigatorio, quando, type Regra, Situacao, useCampos, useDados } from './comum'
import { App } from './contexto'
import { Referencias } from './markdown'
import { QuemRevela } from './revela'
import { Revelar } from './segredo'

export function Segredos() {
  const { versao, atualizar, cofre } = useContext(App)
  const { documentos } = useContext(Referencias)
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Segredo[] }>('GET', '/segredos'), String(versao))
  const [resultado, setResultado] = useState<Guardado>()
  const [troca, setTroca] = useState<Segredo>()
  const [revela, setRevela] = useState<Segredo>()
  const { eu } = useContext(App)
  const feito = (g: Guardado) => {
    setResultado(g)
    atualizar()
  }

  if (erro?.status === 503 || (!cofre && !dados))
    return (
      <>
        <h1>Segredos</h1>
        <Aviso>
          O cofre não está disponível. Para ligar, ponha <code>COMPOSE_PROFILES=cofre</code> no <code>.env</code>, rode{' '}
          <code>docker compose up -d</code> e, na primeira vez, <code>infra/iniciar-cofre.sh</code>. O resto funciona sem ele.
        </Aviso>
        <button type="button" onClick={recarregar}>Tentar de novo</button>
      </>
    )

  return (
    <>
      <h1>Segredos</h1>
      {resultado && <Resultado g={resultado} documentos={documentos} />}
      {!dados ? (
        <Situacao dados={dados} erro={erro} repetir={recarregar} />
      ) : !dados.itens.length ? (
        <p className="discreto">Nenhum segredo que você possa ver.</p>
      ) : (
        <div className="rolagem">
          {/* Os papéis explícitos mantêm a tabela para o leitor de tela quando o CSS a empilha. */}
          <table className="tabela empilha" role="table">
            <thead role="rowgroup">
              <tr role="row">
                {['Rótulo', 'Tipo e grupo', 'Última troca', 'Ações'].map((t) => <th key={t} role="columnheader">{t}</th>)}
              </tr>
            </thead>
            <tbody role="rowgroup">
              {dados.itens.map((s) => (
                <tr key={s.id} role="row">
                  <td role="cell">
                    {s.rotulo}
                    <div className="etiqueta">{`{{secret:${s.id}}}`}</div>
                    {!s.protegida && <div className="discreto">sem proteção do filtro</div>}
                  </td>
                  <td role="cell">
                    {s.tipo}
                    <div className="discreto">{s.grupo_leitura}</div>
                    {(s.responsavel || eu.admin) && (
                      <button type="button" className="ligacao" aria-label={`Quem revela ${s.rotulo}`} onClick={() => setRevela(s)}>Quem revela</button>
                    )}
                  </td>
                  <td role="cell">{nome(s.alterado_por)}<div className="discreto">{quando(s.trocado_em)}</div></td>
                  <td role="cell">
                    <div className="acoes">
                      {s.pode_revelar && (
                        <>
                          <Revelar id={s.id} rotulo={s.rotulo} />
                          <button type="button" aria-label={`Trocar ${s.rotulo}`} onClick={() => setTroca(s)}>Trocar</button>
                        </>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <Novo feito={feito} />
      {revela && <QuemRevela s={revela} fechar={() => setRevela(undefined)} />}
      {troca && (
        <Trocar
          s={troca}
          fechar={() => setTroca(undefined)}
          feito={(g) => {
            setTroca(undefined)
            feito(g)
          }}
        />
      )}
    </>
  )
}

function Resultado({ g, documentos }: { g: Guardado; documentos: Item[] }) {
  const [copiado, setCopiado] = useState('')
  return (
    <Aviso>
      <b>Guardado.</b>
      {g.placeholder && (
        <p>
          Use no texto: <code>{g.placeholder}</code>{' '}
          <button
            type="button"
            onClick={() =>
              navigator.clipboard.writeText(g.placeholder!).then(
                () => setCopiado('Copiado.'),
                () => setCopiado('Não deu para copiar; selecione o texto.'),
              )
            }
          >
            Copiar
          </button>{' '}
          <span aria-live="polite">{copiado}</span>
        </p>
      )}
      {!g.protegida && (
        <p>Atenção: esta senha é curta ou simples demais para o filtro. Ele não vai barrar se alguém a escrever num texto.</p>
      )}
      <p className="discreto">Pode haver outros lugares que você não vê.</p>
      {g.encontrada_em.length > 0 && (
        <>
          <p>A senha já está escrita nestes documentos. Ela continua no histórico, então troque a senha no equipamento:</p>
          <ul>
            {g.encontrada_em.map((f) => (
              <li key={f.documento_id}>
                <Link para={`/documentos/${f.documento_id}/historico`}>
                  {documentos.find((d) => d.id === f.documento_id)?.titulo ?? `documento ${f.documento_id}`}
                </Link>{' '}
                <span className="etiqueta">{f.numeros.map((n) => `r${n}`).join(', ')}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Aviso>
  )
}

const valorValido: Regra = (v) =>
  !v ? 'Digite o valor. Ex.: a senha exata do equipamento, sem aspas.' : new TextEncoder().encode(v).length > 10_000 ? 'Valor longo demais.' : undefined
const REGRAS = {
  rotulo: obrigatorio('Dê um rótulo. Ex.: Roteador da recepção', 200),
  tipo: obrigatorio('Diga o tipo. Ex.: senha, PIN, chave', 200),
  grupo_leitura: FALTA_EQUIPE,
  valor: valorValido,
}

function Novo({ feito }: { feito: (g: Guardado) => void }) {
  const [falha, setFalha] = useState<ErroApi>()
  const [enviando, setEnviando] = useState(false)
  const campos = useCampos(REGRAS)
  const [equipe, setEquipe] = useState<Quem>('')
  // Remonta o seletor depois de guardar: a lista pode ter ganhado a equipe nova.
  const [guardados, setGuardados] = useState(0)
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
          feito(await api<Guardado>('POST', '/segredos', { ...Object.fromEntries(new FormData(form)), grupo_leitura: equipe }))
          form.reset()
          setEquipe('')
          setGuardados((n) => n + 1)
          campos.setErros({})
        } catch (x) {
          setFalha(x as ErroApi)
        }
        setEnviando(false)
      }}
    >
      <h2>Guardar segredo</h2>
      <Campo campos={campos} rotulo="Rótulo" id="rotulo" name="rotulo" maxLength={200} autoComplete="off" />
      <Campo campos={campos} rotulo="Tipo" id="stipo" name="tipo" maxLength={200} defaultValue="senha" autoComplete="off" />
      <EquipeDaSenha key={guardados} campos={campos} rotulo="Equipe que pode mostrar" id="grupo" name="grupo_leitura" valor={equipe} mudar={setEquipe} />
      <Campo campos={campos} rotulo="Valor" id="valor" name="valor" type="password" autoComplete="new-password" />
      {falha && <Falha erro={falha} />}
      <div className="acoes">
        <Envio className="principal" ocupado={enviando} fazendo="Guardando…">Guardar no cofre</Envio>
      </div>
    </form>
  )
}

function Trocar({ s, fechar, feito }: { s: Segredo; fechar: () => void; feito: (g: Guardado) => void }) {
  const [erro, setErro] = useState<unknown>()
  const [enviando, setEnviando] = useState(false)
  const campos = useCampos({ valor: valorValido })
  return (
    <Dialogo titulo={`Trocar ${s.rotulo}`} fechar={fechar}>
      <form
        noValidate
        onSubmit={async (e) => {
          e.preventDefault()
          if (!campos.conferir(e.currentTarget)) return
          setEnviando(true)
          try {
            feito(await api<Guardado>('PUT', `/segredos/${s.id}/valor`, { valor: new FormData(e.currentTarget).get('valor') }))
          } catch (x) {
            setErro(x)
            setEnviando(false)
          }
        }}
      >
        <Campo campos={campos} rotulo="Novo valor" id="novo-valor" name="valor" type="password" autoComplete="new-password" autoFocus />
        {!!erro && <Falha erro={erro} />}
        <div className="acoes">
          <Envio className="principal" ocupado={enviando} fazendo="Trocando…">Trocar valor</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
