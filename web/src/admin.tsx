import { useContext, useState } from 'react'
import { api, type Canal, type Categoria, explicar } from './api'
import { abre, quemVe, requisitos } from './canais'
import { Aviso, Dialogo } from './comum'
import { App } from './contexto'

export type Alvo = { grupo?: Categoria; canal?: Canal; novo?: 'grupo' | 'canal' }

/** Criar, renomear, restringir e arquivar grupo ou canal, com aviso quando muda quem vê. */
export function Administrar({ alvo, fechar }: { alvo: Alvo; fechar: () => void }) {
  const { eu, categorias, atualizar } = useContext(App)
  const [erro, setErro] = useState<string>()
  const eCanal = alvo.novo === 'canal' || !!alvo.canal
  const item = eCanal ? alvo.canal : alvo.grupo
  const titulo = `${item ? 'Editar' : 'Novo'} ${eCanal ? 'canal' : 'grupo'}`

  async function salvar(dados: FormData) {
    const nome = String(dados.get('nome')).trim()
    const quem = String(dados.get('quem')).trim() || null
    const ordem = Number(dados.get('ordem')) || 0
    const arquivado = dados.get('arquivado') === 'on'
    const destino = eCanal ? categorias.find((c) => c.id === Number(dados.get('categoria')))! : undefined

    // Quem precisa passar a ver, antes e depois.
    const antes = alvo.canal ? requisitos(alvo.grupo!.grupo_leitura, alvo.canal.grupo_leitura) : alvo.grupo && !eCanal ? requisitos(alvo.grupo.grupo_leitura, null) : []
    const depois = eCanal ? requisitos(destino!.grupo_leitura, quem) : requisitos(quem, null)
    if (item && abre(antes, depois)) {
      const quantas = alvo.canal ? alvo.canal.informacoes : alvo.grupo!.canais.reduce((n, c) => n + c.informacoes, 0)
      const alguns = !eCanal && alvo.grupo!.canais.some((c) => c.grupo_leitura) ? ' Canais com restrição própria continuam restritos a ela.' : ''
      if (!confirm(`${quantas} informações passam a ser vistas por ${quemVe(depois)}.${alguns} Continuar?`)) return
    }
    const fora = eu.tipo !== 'local' ? depois.filter((g) => !eu.grupos.some((m) => m.toLowerCase() === g.toLowerCase())) : []
    if (fora.length && !confirm(`Você não está em ${fora.join(' nem em ')}. Depois de salvar, você deixa de ver e só a conta local conseguirá desfazer. Continuar?`)) return

    try {
      if (eCanal) {
        const corpo = { categoria_id: destino!.id, nome, ordem, grupo_leitura: quem }
        if (alvo.canal) await api('PUT', `/canais/${alvo.canal.id}`, { ...corpo, arquivado })
        else await api('POST', '/canais', { ...corpo, espaco: dados.get('espaco') })
      } else {
        const corpo = { nome, ordem, grupo_leitura: quem }
        if (alvo.grupo) await api('PUT', `/categorias/${alvo.grupo.id}`, { ...corpo, arquivada: arquivado })
        else await api('POST', '/categorias', corpo)
      }
      atualizar()
      fechar()
    } catch (e) {
      setErro(explicar(e))
    }
  }

  return (
    <Dialogo titulo={titulo} fechar={fechar}>
      <form onSubmit={(e) => (e.preventDefault(), void salvar(new FormData(e.currentTarget)))}>
        <label htmlFor="a-nome">Nome</label>
        <input id="a-nome" name="nome" defaultValue={item?.nome} required maxLength={100} autoFocus autoComplete="off" />
        {eCanal && (
          <>
            <label htmlFor="a-categoria">Grupo</label>
            <select id="a-categoria" name="categoria" defaultValue={alvo.grupo?.id}>
              {categorias.map((c) => <option key={c.id} value={c.id}>{c.nome}</option>)}
            </select>
          </>
        )}
        {alvo.novo === 'canal' && (
          <>
            <label htmlFor="a-espaco">Espaço</label>
            <select id="a-espaco" name="espaco"><option>humano</option><option>hermes</option></select>
          </>
        )}
        <label htmlFor="a-quem">Quem vê (grupo do AD)</label>
        <input id="a-quem" name="quem" defaultValue={item?.grupo_leitura ?? ''} maxLength={200} aria-describedby="a-ajuda" autoComplete="off" />
        <p id="a-ajuda" className="discreto">{eCanal ? 'Vazio: quem vê o grupo. Preenchido: só quem passa nos dois.' : 'Vazio: todos que entram.'}</p>
        <label htmlFor="a-ordem">Ordem</label>
        <input id="a-ordem" name="ordem" type="number" defaultValue={item?.ordem ?? 0} />
        {item && (
          <label className="marcar">
            <input type="checkbox" name="arquivado" defaultChecked={!!(alvo.canal ? alvo.canal.arquivado_em : alvo.grupo?.arquivada_em)} /> Arquivado
          </label>
        )}
        {erro && <Aviso erro>{erro}</Aviso>}
        <div className="acoes">
          <button className="principal">Salvar</button>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
