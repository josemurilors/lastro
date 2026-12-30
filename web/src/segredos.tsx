import { useContext, useState } from 'react'
import { api, ErroApi, explicar, type Guardado, type Item, type Segredo } from './api'
import { Aviso, Dialogo, Link, nome, quando, Situacao, useDados } from './comum'
import { App } from './contexto'
import { Referencias } from './markdown'
import { Revelar } from './segredo'

export function Segredos() {
  const { versao, atualizar, cofre } = useContext(App)
  const { documentos } = useContext(Referencias)
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Segredo[] }>('GET', '/segredos'), String(versao))
  const [resultado, setResultado] = useState<Guardado>()
  const [troca, setTroca] = useState<Segredo>()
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
          <table className="tabela">
            <thead>
              <tr><th>Rótulo</th><th>Tipo e grupo</th><th>Última troca</th><th>Ações</th></tr>
            </thead>
            <tbody>
              {dados.itens.map((s) => (
                <tr key={s.id}>
                  <td>
                    {s.rotulo}
                    <div className="etiqueta">{`{{secret:${s.id}}}`}</div>
                    {!s.protegida && <div className="discreto">sem proteção do filtro</div>}
                  </td>
                  <td>{s.tipo}<div className="discreto">{s.grupo_leitura}</div></td>
                  <td>{nome(s.alterado_por)}<div className="discreto">{quando(s.trocado_em)}</div></td>
                  <td>
                    <div className="acoes">
                      <Revelar id={s.id} rotulo={s.rotulo} />
                      <button type="button" aria-label={`Trocar ${s.rotulo}`} onClick={() => setTroca(s)}>Trocar</button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <Novo feito={feito} />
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
      {g.encontrada_em_outros > 0 && <p>A senha também está escrita em {g.encontrada_em_outros} lugar(es) que você não vê. Troque-a no equipamento.</p>}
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

function Novo({ feito }: { feito: (g: Guardado) => void }) {
  const [falha, setFalha] = useState<ErroApi>()
  const [enviando, setEnviando] = useState(false)
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        const form = e.currentTarget
        setEnviando(true)
        setFalha(undefined)
        try {
          feito(await api<Guardado>('POST', '/segredos', Object.fromEntries(new FormData(form))))
          form.reset()
        } catch (x) {
          setFalha(x as ErroApi)
        }
        setEnviando(false)
      }}
    >
      <h2>Guardar segredo</h2>
      <label htmlFor="rotulo">Rótulo</label>
      <input id="rotulo" name="rotulo" required maxLength={200} autoComplete="off" />
      <label htmlFor="stipo">Tipo</label>
      <input id="stipo" name="tipo" required maxLength={200} defaultValue="senha" autoComplete="off" />
      <label htmlFor="grupo">Grupo que pode mostrar</label>
      <input id="grupo" name="grupo_leitura" required maxLength={200} autoComplete="off" />
      <label htmlFor="valor">Valor</label>
      <input id="valor" name="valor" type="password" required autoComplete="new-password" />
      {falha && <Aviso erro>{explicar(falha)}</Aviso>}
      <div className="acoes">
        <button className="principal" disabled={enviando}>Guardar no cofre</button>
      </div>
    </form>
  )
}

function Trocar({ s, fechar, feito }: { s: Segredo; fechar: () => void; feito: (g: Guardado) => void }) {
  const [erro, setErro] = useState<string>()
  const [enviando, setEnviando] = useState(false)
  return (
    <Dialogo titulo={`Trocar ${s.rotulo}`} fechar={fechar}>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          setEnviando(true)
          try {
            feito(await api<Guardado>('PUT', `/segredos/${s.id}/valor`, { valor: new FormData(e.currentTarget).get('valor') }))
          } catch (x) {
            setErro(explicar(x))
            setEnviando(false)
          }
        }}
      >
        <label htmlFor="novo-valor">Novo valor</label>
        <input id="novo-valor" name="valor" type="password" required autoComplete="new-password" autoFocus />
        {erro && <Aviso erro>{erro}</Aviso>}
        <div className="acoes">
          <button className="principal" disabled={enviando}>Trocar valor</button>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
