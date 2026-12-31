import { useEffect, useState } from 'react'
import { api, ErroApi, explicar } from './api'
import { Aviso, Dialogo, Envio } from './comum'

/**
 * Botão Mostrar. O valor vive só no estado deste componente: some em 30 s, ao trocar de aba e ao
 * sair da tela, e nunca vai para URL, título, console ou armazenamento.
 */
export function Revelar({ id, rotulo }: { id: string; rotulo: string }) {
  const [valor, setValor] = useState<string>()
  const [erro, setErro] = useState<string>()
  const [pedirSenha, setPedirSenha] = useState<'mostrar' | 'copiar'>()
  const [copiado, setCopiado] = useState('')
  const [buscando, setBuscando] = useState<'mostrar' | 'copiar'>()

  useEffect(() => {
    if (valor === undefined) return
    const esconder = () => setValor(undefined)
    const relogio = setTimeout(esconder, 30_000)
    const aba = () => document.hidden && esconder()
    document.addEventListener('visibilitychange', aba)
    return () => {
      clearTimeout(relogio)
      document.removeEventListener('visibilitychange', aba)
    }
  }, [valor])

  /** Copiar não mostra: o valor vai direto para a área de transferência. */
  async function buscar(para: 'mostrar' | 'copiar') {
    setErro(undefined)
    setCopiado('')
    setBuscando(para)
    try {
      const { valor } = await api<{ valor: string }>('POST', `/segredos/${id}/revelar`)
      // Quem trocou de aba durante o pedido não pode achar a senha aberta ao voltar.
      if (para === 'mostrar') document.hidden || setValor(valor)
      else
        await navigator.clipboard.writeText(valor).then(
          () => setCopiado('Copiado.'),
          () => setCopiado('O navegador não deixou copiar. Clique em Copiar de novo; se continuar, libere a área de transferência nas permissões do site.'),
        )
    } catch (e) {
      if (e instanceof ErroApi && e.status === 428) setPedirSenha(para)
      else setErro(explicar(e))
    } finally {
      setBuscando(undefined)
    }
  }

  return (
    <>
      {valor === undefined ? <span aria-hidden="true">••••••</span> : <output aria-label={`valor de ${rotulo}`}>{valor}</output>}
      <Envio type="button" ocupado={buscando === 'mostrar'} fazendo="Abrindo…" aria-label={`${buscando === 'mostrar' ? 'Abrindo' : valor === undefined ? 'Mostrar' : 'Esconder'} ${rotulo}`} onClick={() => (valor === undefined ? void buscar('mostrar') : setValor(undefined))}>
        {valor === undefined ? 'Mostrar' : 'Esconder'}
      </Envio>
      <Envio type="button" ocupado={buscando === 'copiar'} fazendo="Copiando…" aria-label={`${buscando === 'copiar' ? 'Copiando' : 'Copiar'} ${rotulo}`} onClick={() => void buscar('copiar')}>
        Copiar
      </Envio>
      <span role="status">{copiado}</span>
      {erro && <span role="alert">{erro}</span>}
      {pedirSenha && (
        <Confirmar
          para="mostrar segredos"
          fechar={() => setPedirSenha(undefined)}
          feito={() => {
            setPedirSenha(undefined)
            void buscar(pedirSenha)
          }}
        />
      )}
    </>
  )
}

/** Diálogo de senha para o que o servidor responde 428; `para` completa a frase. */
export function Confirmar({ para, fechar, feito }: { para: string; fechar: () => void; feito: () => void }) {
  const [erro, setErro] = useState<string>()
  const [enviando, setEnviando] = useState(false)
  return (
    <Dialogo titulo="Confirme sua senha" fechar={fechar}>
      <p>Para {para}, repita a senha da sua conta. Vale por 10 minutos.</p>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          setEnviando(true)
          const senha = new FormData(e.currentTarget).get('senha')
          try {
            await api('POST', '/sessao/confirmar', { senha })
            feito()
          } catch (x) {
            const errada = x instanceof ErroApi && x.status === 401
            // 401 aqui também pode ser sessão vencida: esta consulta reabre a entrada nesse caso.
            if (errada) api('GET', '/feed?limite=1').catch(() => {})
            setErro(errada ? 'Senha não confere.' : explicar(x))
            setEnviando(false)
          }
        }}
      >
        <label htmlFor="confirmar">Senha</label>
        <input id="confirmar" name="senha" type="password" autoComplete="current-password" required autoFocus />
        {erro && <Aviso erro>{erro}</Aviso>}
        <div className="acoes">
          <Envio className="principal" ocupado={enviando} fazendo="Confirmando…">Confirmar</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
