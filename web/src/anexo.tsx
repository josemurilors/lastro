import { useContext, useState } from 'react'
import { createPortal } from 'react-dom'
import { api, ErroApi } from './api'
import { dia, Dialogo } from './comum'
import { App } from './contexto'
import { Salvar, useGravar } from './gravar'

/** Imagem de uma página: abre em tamanho maior e, para o administrador, apaga de vez. */
export function Anexo({ id, alt }: { id: string; alt?: string }) {
  const [ausente, setAusente] = useState<string>()
  const [aberta, abrir] = useState(false)

  // A `<img>` não diz por que falhou; 410 traz quem apagou e quando.
  const conferir = () =>
    api('GET', `/anexos/${id}`).then(
      () => setAusente('imagem indisponível'),
      (e) => {
        const c = e instanceof ErroApi && e.status === 410 ? (e.corpo as { apagado_por?: string; apagado_em?: string }) : undefined
        // O Postgres manda `2026-01-02 10:00:00+00`.
        const em = c?.apagado_em?.replace(' ', 'T').replace(/([+-]\d\d)$/, '$1:00')
        setAusente(c ? `imagem apagada por ${c.apagado_por ?? 'um administrador'}${em ? ` em ${dia(em)}` : ''}` : 'imagem indisponível')
      },
    )

  if (ausente) return <span role="status">{ausente}</span>
  return (
    <>
      <button type="button" className="anexo" title="Ampliar" onClick={() => abrir(true)}>
        <img src={`/api/anexos/${id}`} alt={alt || 'imagem sem descrição'} onError={() => void conferir()} />
      </button>
      {aberta &&
        createPortal(
          // No React, o evento do portal sobe até o editor: Esc o fecharia e colar iria para ele.
          <div onKeyDown={(e) => e.stopPropagation()} onPaste={(e) => e.stopPropagation()} onSubmit={(e) => e.stopPropagation()}>
            <Ampliada
              id={id}
              alt={alt}
              fechar={() => abrir(false)}
              apagada={() => {
                abrir(false)
                void conferir()
              }}
            />
          </div>,
          document.body,
        )}
    </>
  )
}

function Ampliada({ id, alt, fechar, apagada }: { id: string; alt?: string; fechar: () => void; apagada: () => void }) {
  const { eu } = useContext(App)
  const [apagar, setApagar] = useState(false)
  const [motivo, setMotivo] = useState('')
  const { gravar, ocupado, dialogos } = useGravar(undefined, 'apagar a imagem de vez')
  return (
    <Dialogo titulo={alt || 'Imagem sem descrição'} fechar={fechar}>
      <img className="ampliada" src={`/api/anexos/${id}`} alt={alt || 'imagem sem descrição'} />
      {apagar ? (
        <form
          onSubmit={(e) => {
            e.preventDefault()
            void gravar('DELETE', `/anexos/${id}`, { motivo }, apagada)
          }}
        >
          <p>A imagem some do banco, inclusive das versões antigas, e não volta. Cópias de segurança antigas ainda a têm.</p>
          <label htmlFor={`motivo-${id}`}>Motivo</label>
          <input id={`motivo-${id}`} value={motivo} onChange={(e) => setMotivo(e.target.value)} required maxLength={500} autoFocus />
          {dialogos}
          <Salvar ocupado={ocupado} fechar={() => setApagar(false)}>Apagar de vez</Salvar>
        </form>
      ) : (
        <div className="acoes">
          <button type="button" autoFocus onClick={fechar}>Fechar</button>
          {eu.admin && <button type="button" onClick={() => setApagar(true)}>Apagar de vez…</button>}
        </div>
      )}
    </Dialogo>
  )
}
