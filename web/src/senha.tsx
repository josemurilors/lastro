import { type FormEvent, useState } from 'react'
import { api, ErroApi, explicar } from './api'
import { Aviso, Dialogo } from './comum'

const CAMPOS = [
  { nome: 'atual', rotulo: 'Senha atual', auto: 'current-password' },
  { nome: 'nova', rotulo: 'Nova senha', auto: 'new-password', dica: 'Mínimo de 12 caracteres' },
  { nome: 'repetida', rotulo: 'Repita a nova senha', auto: 'new-password' },
] as const

type Nome = (typeof CAMPOS)[number]['nome']
type Erros = Partial<Record<Nome, string>>

/** O que há de errado em cada campo. A senha atual não tem mínimo: pode ser provisória. */
function conferir({ atual, nova, repetida }: Record<Nome, string>): Erros {
  return {
    atual: atual ? undefined : 'Digite a senha atual',
    nova: [...nova].length < 12 ? 'Use pelo menos 12 caracteres' : nova === atual ? 'A nova precisa ser diferente da atual' : undefined,
    repetida: repetida === nova ? undefined : 'As senhas não são iguais',
  }
}

const valores = (form: HTMLFormElement) => Object.fromEntries(new FormData(form)) as Record<Nome, string>

/** Troca da senha da conta local. As senhas ficam só nos campos: nada em URL, estado ou armazenamento. */
export function TrocarSenha({ fechar }: { fechar: () => void }) {
  const [erros, setErros] = useState<Erros>({})
  const [falha, setFalha] = useState<string>()
  const [enviando, setEnviando] = useState(false)
  const [trocada, setTrocada] = useState(false)

  async function salvar(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = e.currentTarget
    const v = valores(form)
    const achados = conferir(v)
    setErros(achados)
    const primeiro = CAMPOS.find((c) => achados[c.nome])
    if (primeiro) return (form.elements.namedItem(primeiro.nome) as HTMLInputElement).focus()
    setEnviando(true)
    setFalha(undefined)
    try {
      await api('POST', '/sessao/senha', { atual: v.atual, nova: v.nova })
      setTrocada(true)
    } catch (x) {
      const campo = x instanceof ErroApi && x.status === 422 ? CAMPOS.find((c) => c.nome === x.corpo.campo) : undefined
      if (x instanceof ErroApi && campo) {
        const texto = x.corpo.erro ?? ''
        setErros({ [campo.nome]: texto.charAt(0).toUpperCase() + texto.slice(1) })
      } else setFalha(explicar(x))
      setEnviando(false)
    }
  }

  return (
    <Dialogo titulo="Trocar senha" fechar={fechar}>
      {trocada ? (
        <>
          <Aviso>Senha trocada. As outras sessões desta conta foram encerradas.</Aviso>
          <div className="acoes">
            <button type="button" className="principal" autoFocus onClick={fechar}>Fechar</button>
          </div>
        </>
      ) : (
        <form noValidate onSubmit={salvar}>
          {CAMPOS.map((c) => (
            <div key={c.nome}>
              <label htmlFor={`senha-${c.nome}`}>{c.rotulo}</label>
              <input
                id={`senha-${c.nome}`}
                name={c.nome}
                type="password"
                autoComplete={c.auto}
                autoFocus={c.nome === 'atual'}
                aria-invalid={!!erros[c.nome]}
                aria-describedby={`senha-${c.nome}-nota`}
                onBlur={(e) => {
                  const achado = conferir(valores(e.currentTarget.form!))[c.nome]
                  setErros((a) => ({ ...a, [c.nome]: achado }))
                }}
              />
              <p id={`senha-${c.nome}-nota`} className={erros[c.nome] ? 'nota-campo erro' : 'nota-campo'} aria-live="polite">
                {erros[c.nome] ?? ('dica' in c ? c.dica : '')}
              </p>
            </div>
          ))}
          {falha && <Aviso erro>{falha}</Aviso>}
          <div className="acoes">
            <button className="principal" disabled={enviando}>Trocar senha</button>
            <button type="button" onClick={fechar}>Cancelar</button>
          </div>
        </form>
      )}
    </Dialogo>
  )
}
