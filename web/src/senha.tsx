import { type FormEvent, useState } from 'react'
import { api, ErroApi } from './api'
import { Aviso, Campo, Dialogo, Envio, Falha, type Regra, useCampos } from './comum'

const CAMPOS = [
  { nome: 'atual', rotulo: 'Senha atual', auto: 'current-password' },
  { nome: 'nova', rotulo: 'Nova senha', auto: 'new-password', dica: 'Mínimo de 12 caracteres' },
  { nome: 'repetida', rotulo: 'Repita a nova senha', auto: 'new-password' },
] as const

const outro = (e: HTMLInputElement, nome: string) => (e.form!.elements.namedItem(nome) as HTMLInputElement).value
// A senha atual não tem mínimo: pode ser provisória.
const REGRAS: Record<string, Regra> = {
  atual: (v) => (v ? undefined : 'Digite a senha atual'),
  nova: (v, e) => ([...v].length < 12 ? 'Use pelo menos 12 caracteres' : v === outro(e, 'atual') ? 'A nova precisa ser diferente da atual' : undefined),
  repetida: (v, e) => (v === outro(e, 'nova') ? undefined : 'As senhas não são iguais'),
}

/** Troca da senha da conta local. As senhas ficam só nos campos: nada em URL, estado ou armazenamento. */
export function TrocarSenha({ fechar }: { fechar: () => void }) {
  const [trocada, setTrocada] = useState(false)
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
        <FormSenha feito={() => setTrocada(true)} cancelar={fechar} />
      )}
    </Dialogo>
  )
}

export function FormSenha({ rotulo, feito, cancelar }: { rotulo?: string; feito: () => void; cancelar: () => void }) {
  const campos = useCampos(REGRAS)
  const [falha, setFalha] = useState<unknown>()
  const [enviando, setEnviando] = useState(false)

  async function salvar(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (!campos.conferir(e.currentTarget)) return
    const v = new FormData(e.currentTarget)
    setEnviando(true)
    setFalha(undefined)
    try {
      await api('POST', '/sessao/senha', { atual: v.get('atual'), nova: v.get('nova') })
      feito()
    } catch (x) {
      const campo = x instanceof ErroApi && x.status === 422 ? CAMPOS.find((c) => c.nome === x.corpo.campo) : undefined
      if (x instanceof ErroApi && campo) {
        const texto = x.corpo.erro ?? ''
        campos.setErros({ [campo.nome]: texto.charAt(0).toUpperCase() + texto.slice(1) })
      } else setFalha(x)
      setEnviando(false)
    }
  }

  return (
    <form noValidate onSubmit={salvar}>
      {CAMPOS.map((c) => (
        <Campo key={c.nome} campos={campos} rotulo={c.nome === 'atual' && rotulo ? rotulo : c.rotulo} id={`senha-${c.nome}`} name={c.nome} type="password" autoComplete={c.auto} autoFocus={c.nome === 'atual'} dica={'dica' in c ? c.dica : undefined} />
      ))}
      {!!falha && <Falha erro={falha} />}
      <div className="acoes">
        <Envio className="principal" ocupado={enviando} fazendo="Trocando…">Trocar senha</Envio>
        <button type="button" onClick={cancelar}>Cancelar</button>
      </div>
    </form>
  )
}
