import { useContext, useState } from 'react'
import { api, type Canal, type Categoria, type Espaco } from './api'
import { abre, quemVe, requisitos } from './canais'
import { Campo, Dialogo, Envio, Falha, obrigatorio, type Regra, useCampos } from './comum'
import { App } from './contexto'

export type Alvo = { grupo?: Categoria; canal?: Canal; novo?: 'grupo' | 'canal'; espaco?: Espaco }

const REGRAS: Record<string, Regra> = {
  nome: obrigatorio('Dê um nome. Ex.: reforma', 100),
  quem: (v) => (v && !v.trim() ? 'Só espaços. Deixe vazio ou escreva o grupo. Ex.: lastro-redes' : undefined),
  ordem: (v, e) => (e.validity.badInput || !Number.isInteger(Number(v)) ? 'Use um número inteiro. Ex.: 10' : undefined),
}

/** Criar, renomear, restringir e arquivar grupo ou canal, com aviso quando muda quem vê. */
export function Administrar({ alvo, fechar }: { alvo: Alvo; fechar: () => void }) {
  const { eu, categorias, atualizar } = useContext(App)
  const [erro, setErro] = useState<unknown>()
  const [salvando, setSalvando] = useState(false)
  const campos = useCampos(REGRAS)
  const eCanal = alvo.novo === 'canal' || !!alvo.canal
  const item = eCanal ? alvo.canal : alvo.grupo
  const espaco = alvo.grupo?.espaco ?? alvo.espaco ?? 'humano'
  const daIa = espaco === 'ia'
  const titulo = `${item ? 'Editar' : 'Novo'} ${eCanal ? 'canal' : 'grupo'}`

  async function salvar(dados: FormData) {
    const nome = String(dados.get('nome')).trim()
    const quem = String(dados.get('quem') ?? '').trim() || null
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

    setSalvando(true)
    setErro(undefined)
    try {
      if (eCanal) {
        const corpo = { categoria_id: destino!.id, nome, ordem, grupo_leitura: quem }
        if (alvo.canal) await api('PUT', `/canais/${alvo.canal.id}`, { ...corpo, arquivado })
        else await api('POST', '/canais', corpo)
      } else {
        const corpo = { nome, ordem, grupo_leitura: quem }
        if (alvo.grupo) await api('PUT', `/categorias/${alvo.grupo.id}`, { ...corpo, arquivada: arquivado })
        else await api('POST', '/categorias', { ...corpo, espaco })
      }
      atualizar()
      fechar()
    } catch (e) {
      setErro(e)
      setSalvando(false)
    }
  }

  return (
    <Dialogo titulo={titulo} fechar={fechar}>
      <form noValidate onSubmit={(e) => (e.preventDefault(), campos.conferir(e.currentTarget) && void salvar(new FormData(e.currentTarget)))}>
        <Campo campos={campos} rotulo="Nome" id="a-nome" name="nome" defaultValue={item?.nome} maxLength={100} autoFocus autoComplete="off" />
        {eCanal && (
          <>
            <label htmlFor="a-categoria">Grupo</label>
            <select id="a-categoria" name="categoria" defaultValue={alvo.grupo?.id}>
              {categorias.filter((c) => c.espaco === espaco).map((c) => <option key={c.id} value={c.id}>{c.nome}</option>)}
            </select>
          </>
        )}
        {daIa ? (
          <p className="discreto">Espaço IA: só administradores veem.</p>
        ) : (
          <Campo campos={campos} rotulo="Quem vê (grupo do AD)" id="a-quem" name="quem" defaultValue={item?.grupo_leitura ?? ''} maxLength={200} autoComplete="off" dica={eCanal ? 'Vazio: quem vê o grupo. Preenchido: só quem passa nos dois.' : 'Vazio: todos que entram.'} />
        )}
        <Campo campos={campos} rotulo="Ordem" id="a-ordem" name="ordem" type="number" defaultValue={item?.ordem ?? 0} />
        {item && (
          <label className="marcar">
            <input type="checkbox" name="arquivado" defaultChecked={!!(alvo.canal ? alvo.canal.arquivado_em : alvo.grupo?.arquivada_em)} /> Arquivado
          </label>
        )}
        {!!erro && <Falha erro={erro} />}
        <div className="acoes">
          <Envio className="principal" ocupado={salvando} fazendo="Salvando…">Salvar</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
