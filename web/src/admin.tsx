import { useContext, useState } from 'react'
import type { Canal, Categoria, Espaco } from './api'
import { Campo, Dialogo, Envio, obrigatorio, type Regra, useCampos } from './comum'
import type { Lugar } from './acesso'
import { emArvore, nomeDoGrupo, paiDe } from './canais'
import { App } from './contexto'
import { useGravar } from './gravar'

export type Alvo = { grupo?: Categoria; canal?: Canal; novo?: 'grupo' | 'canal'; espaco?: Espaco; pai?: Categoria; apagar?: boolean; /** Canal novo em qualquer grupo; `grupo` é só a sugestão. */ escolher?: boolean }

const REGRAS: Record<string, Regra> = {
  nome: obrigatorio('Dê um nome. Ex.: reforma', 100),
  ordem: (v, e) => (e.validity.badInput || !Number.isInteger(Number(v)) ? 'Use um número inteiro. Ex.: 10' : undefined),
}

type Props = { alvo: Alvo; fechar: () => void; quemAcessa: (l: Lugar) => void }

export function Administrar(props: Props) {
  const { grupo, apagar } = props.alvo
  return apagar && grupo ? <Apagar grupo={grupo} fechar={props.fechar} /> : <Editar {...props} />
}

function Apagar({ grupo, fechar }: { grupo: Categoria; fechar: () => void }) {
  const { categorias, atualizar } = useContext(App)
  const { gravar, ocupado, dialogos } = useGravar(undefined, 'apagar o grupo')
  const subgrupos = categorias.filter((s) => s.pai_id === grupo.id)
  const canais = [grupo, ...subgrupos].flatMap((g) => g.canais)
  const paginas = canais.reduce((n, c) => n + c.informacoes, 0)
  const feito = () => {
    atualizar()
    fechar()
  }
  return (
    <Dialogo titulo={`Apagar o grupo ${grupo.nome}`} fechar={fechar}>
      <form onSubmit={(e) => (e.preventDefault(), void gravar('DELETE', `/categorias/${grupo.id}`, {}, feito))}>
        <p>Somem para todos, junto com o grupo:</p>
        <ul>
          {!!subgrupos.length && <li>Subgrupos: {subgrupos.map((s) => s.nome).join(', ')}</li>}
          <li>Canais: {canais.length}</li>
          <li>Páginas, contando as arquivadas: {paginas}</li>
          <li>As senhas guardadas nesses canais</li>
        </ul>
        <p>Não dá para desfazer pela tela. O histórico continua no banco, e só quem cuida do servidor consegue trazer o grupo de volta.</p>
        {dialogos}
        <div className="acoes">
          <Envio className="principal" ocupado={ocupado} fazendo="Apagando…">Apagar grupo</Envio>
          <button type="button" autoFocus onClick={fechar}>Cancelar</button>
        </div>
      </form>
    </Dialogo>
  )
}

/** Criar, renomear, mover e arquivar grupo ou canal. Quem acessa tem diálogo próprio. */
function Editar({ alvo, fechar, quemAcessa }: Props) {
  const { categorias, atualizar, eu } = useContext(App)
  const { gravar, ocupado, dialogos } = useGravar()
  // Pelos botões da lateral, o lugar do grupo novo é escolhido aqui: um espaço ou, para subgrupo, o id do grupo.
  const [onde, setOnde] = useState(eu.poderes.includes('canais') ? 'humano' : eu.poderes.includes('espaco_ia') ? 'ia' : '')
  const campos = useCampos(REGRAS)
  const eCanal = alvo.novo === 'canal' || !!alvo.canal
  const item = eCanal ? alvo.canal : alvo.grupo
  const gerencia = emArvore(categorias.filter((g) => g.nivel >= 3 && !g.arquivada_em))
  const raizes = gerencia.filter((g) => !g.pai_id)
  const escolheOnde = alvo.novo === 'grupo' && !alvo.espaco
  const dentro = escolheOnde ? raizes.find((g) => String(g.id) === (onde || String(raizes[0]?.id))) : alvo.pai
  const espaco = alvo.grupo?.espaco ?? alvo.espaco ?? dentro?.espaco ?? (onde === 'ia' ? 'ia' : 'humano')
  const daIa = espaco === 'ia'
  const pai = dentro ?? (!eCanal && alvo.grupo ? paiDe(categorias, alvo.grupo) : undefined)
  const titulo = `${item ? 'Editar' : 'Novo'} ${eCanal ? 'canal' : pai ? 'subgrupo' : 'grupo'}`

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
      else void gravar('POST', '/categorias', { ...corpo, espaco, pai_id: pai?.id }, feito)
    }
  }

  return (
    <Dialogo titulo={titulo} fechar={fechar}>
      <form noValidate onSubmit={(e) => (e.preventDefault(), campos.conferir(e.currentTarget) && salvar(new FormData(e.currentTarget)))}>
        <Campo campos={campos} rotulo="Nome" id="a-nome" name="nome" defaultValue={item?.nome} maxLength={100} autoFocus autoComplete="off" />
        {escolheOnde && (
          <>
            <label htmlFor="a-onde">Onde fica</label>
            <select id="a-onde" value={onde || String(raizes[0]?.id)} onChange={(e) => setOnde(e.target.value)}>
              {eu.poderes.includes('canais') && <option value="humano">Humanos</option>}
              {eu.poderes.includes('espaco_ia') && <option value="ia">IA</option>}
              {!!raizes.length && (
                <optgroup label="Subgrupo de">
                  {raizes.map((g) => <option key={g.id} value={g.id}>{g.espaco === 'ia' && 'IA · '}{g.nome}</option>)}
                </optgroup>
              )}
            </select>
          </>
        )}
        {eCanal && (
          <>
            <label htmlFor="a-categoria">Grupo</label>
            <select id="a-categoria" name="categoria" defaultValue={alvo.grupo?.id}>
              {(alvo.grupo && !alvo.escolher ? categorias.filter((c) => c.espaco === espaco) : gerencia).map((c) => (
                <option key={c.id} value={c.id}>{alvo.escolher && c.espaco === 'ia' && 'IA · '}{nomeDoGrupo(categorias, c)}</option>
              ))}
            </select>
          </>
        )}
        {alvo.escolher ? null : daIa ? (
          <p className="discreto">Espaço IA: entra quem pode ver o espaço IA.</p>
        ) : pai ? (
          <p className="discreto">Dentro do grupo {pai.nome}: quem acessa é o mesmo de lá.</p>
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
