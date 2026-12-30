import { useContext } from 'react'
import type { Canal, Categoria, Espaco } from './api'
import { Campo, Dialogo, Envio, obrigatorio, type Regra, useCampos } from './comum'
import type { Lugar } from './acesso'
import { App } from './contexto'
import { useGravar } from './gravar'

export type Alvo = { grupo?: Categoria; canal?: Canal; novo?: 'grupo' | 'canal'; espaco?: Espaco }

const REGRAS: Record<string, Regra> = {
  nome: obrigatorio('Dê um nome. Ex.: reforma', 100),
  ordem: (v, e) => (e.validity.badInput || !Number.isInteger(Number(v)) ? 'Use um número inteiro. Ex.: 10' : undefined),
}

/** Criar, renomear, mover e arquivar grupo ou canal. Quem acessa tem diálogo próprio. */
export function Administrar({ alvo, fechar, quemAcessa }: { alvo: Alvo; fechar: () => void; quemAcessa: (l: Lugar) => void }) {
  const { categorias, atualizar } = useContext(App)
  const { gravar, ocupado, dialogos } = useGravar()
  const campos = useCampos(REGRAS)
  const eCanal = alvo.novo === 'canal' || !!alvo.canal
  const item = eCanal ? alvo.canal : alvo.grupo
  const espaco = alvo.grupo?.espaco ?? alvo.espaco ?? 'humano'
  const daIa = espaco === 'ia'
  const titulo = `${item ? 'Editar' : 'Novo'} ${eCanal ? 'canal' : 'grupo'}`

  function salvar(dados: FormData) {
    const nome = String(dados.get('nome')).trim()
    // Devolver o valor gravado não mexe em quem acessa.
    const grupo_leitura = item?.grupo_leitura ?? null
    const ordem = Number(dados.get('ordem')) || 0
    const arquivado = dados.get('arquivado') === 'on'
    const feito = () => {
      atualizar()
      fechar()
    }
    if (eCanal) {
      const corpo = { categoria_id: Number(dados.get('categoria')), nome, ordem, grupo_leitura }
      if (alvo.canal) void gravar('PUT', `/canais/${alvo.canal.id}`, { ...corpo, arquivado }, feito)
      else void gravar('POST', '/canais', corpo, feito)
    } else {
      const corpo = { nome, ordem, grupo_leitura }
      if (alvo.grupo) void gravar('PUT', `/categorias/${alvo.grupo.id}`, { ...corpo, arquivada: arquivado }, feito)
      else void gravar('POST', '/categorias', { ...corpo, espaco }, feito)
    }
  }

  return (
    <Dialogo titulo={titulo} fechar={fechar}>
      <form noValidate onSubmit={(e) => (e.preventDefault(), campos.conferir(e.currentTarget) && salvar(new FormData(e.currentTarget)))}>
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
          <p className="discreto">Espaço IA: entra quem pode ver o espaço IA.</p>
        ) : alvo.grupo && !eCanal ? (
          <p><button type="button" onClick={() => quemAcessa({ grupo: alvo.grupo! })}>Quem acessa o grupo</button></p>
        ) : (
          !item && <p className="discreto">Depois de criar, use "Quem acessa" para escolher as pessoas.</p>
        )}
        <Campo campos={campos} rotulo="Ordem" id="a-ordem" name="ordem" type="number" defaultValue={item?.ordem ?? 0} />
        {item && (
          <label className="marcar">
            <input type="checkbox" name="arquivado" defaultChecked={!!(alvo.canal ? alvo.canal.arquivado_em : alvo.grupo?.arquivada_em)} /> Arquivado
          </label>
        )}
        {dialogos}
        <div className="acoes">
          <Envio className="principal" ocupado={ocupado} fazendo="Salvando…">Salvar</Envio>
          <button type="button" onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}
