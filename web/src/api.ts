export type Espaco = 'humano' | 'ia'
export type Autor = { nome: string; login: string; ativo: boolean; ia?: boolean }
export type Eu = { id: number; emergencia: boolean; provisoria: boolean; senha_refeita_por: string | null; login: string; nome: string; tipo: 'local' | 'pessoa'; grupos: string[]; admin: boolean; poderes: string[]; csrf: string }
export type Item = { id: number; tipo: string; canal_id: number; espaco: Espaco; titulo: string; arquivado_em: string | null; atualizado_em: string; autor: Autor; /** Só na busca; U+0001 e U+0002 cercam os termos achados. */ trecho?: string; secao?: { titulo: string; ancora: string } }
export type Documento = {
  id: number; tipo: string; canal_id: number; espaco: string; arquivado_em: string | null; numero: number; titulo: string
  conteudo: string; resumo: string; criada_em: string; autor: Autor
  links: { texto: string; destino_id: number | null }[]
  /** Só as que a pessoa vê. `revisao` é a citada; `atual`, a de agora. */
  fontes: { id: number; titulo: string; revisao: number; atual: number }[]
  /** Só vem para informação do espaço IA. */
  estado_revisao?: 'nao_revisado' | 'revisado'
}
export type Revisao = { numero: number; titulo: string; resumo: string; linhas_mais: number; linhas_menos: number; restaurada_de: number | null; criada_em: string; expurgada: boolean; autor: Autor }
export type Evento = { seq: number; quando: string; acao: string; documento_id?: number; canal_id?: number; numero?: number; titulo?: string; resumo?: string; linhas_mais?: number; linhas_menos?: number; segredo_id?: string; rotulo?: string; autor?: Autor }
export type Segredo = { id: string; rotulo: string; tipo: string; grupo_leitura: string; trocado_em: string; protegida: boolean; alterado_por: Autor; pode_revelar: boolean; responsavel: boolean }
export type Guardado = Achado & { id?: string; placeholder?: string; protegida: boolean }

export type Canal = { nivel: number; id: number; nome: string; ordem: number; grupo_leitura: string | null; arquivado_em: string | null; restrito: boolean; informacoes: number }
export type Categoria = { nivel: number; id: number; nome: string; espaco: Espaco; ordem: number; grupo_leitura: string | null; arquivada_em: string | null; pai_id: number | null; canais: Canal[] }
export type Informacao = { id: number; tipo: string; numero: number; titulo: string; conteudo: string; criado_em: string; atualizado_em: string; autor: Autor; editor: Autor }
export type Achado = { encontrada_em: { documento_id: number; numeros: number[] }[] }
export type Salvo = { id?: number; numero: number; segredos: (Achado & { id: string; protegida: boolean })[] }

export class ErroApi extends Error {
  /** `incerto`: gravação sem resposta; o servidor pode ter salvo. */
  constructor(public status: number, public corpo: { erro?: string; campo?: string; motivo?: string; atual?: Documento; previa?: unknown; id?: string; pode_atualizar?: boolean; conflitos?: { pagina: string | null; motivo: string }[]; barradas?: { pagina: string | null; linha: number | null; motivo: string }[] }, public incerto = false) {
    super(corpo.erro ?? `erro ${status}`)
  }
}

let csrf = ''
let aoVencer = () => {}
export function sessao(token: string, vencida?: () => void) {
  csrf = token
  if (vencida) aoVencer = vencida
}

const DEMORA = 10_000
const leiturasLentas = new Set<AbortController>()
let gravacoesLentas = 0
const ouvintes = new Set<() => void>()
const avisar = () => ouvintes.forEach((f) => f())

/** Pedidos sem resposta há mais de 10 s. Só leitura se cancela: abortar gravação não a desfaz. */
export const demora = {
  assinar: (f: () => void) => (ouvintes.add(f), () => void ouvintes.delete(f)),
  /** Dois dígitos: há leitura lenta, há gravação lenta. */
  ver: () => `${Number(leiturasLentas.size > 0)}${Number(gravacoesLentas > 0)}`,
  cancelar: () => leiturasLentas.forEach((c) => c.abort()),
}

// Entrar, confirmar a senha e revelar não gravam nada que se duplique.
const repetivel = (metodo: string, rota: string) => metodo === 'GET' || /^\/sessao(\/local|\/confirmar)?$|\/revelar$/.test(rota) && metodo === 'POST'

const semResposta = (leitura: boolean, status = 0) =>
  leitura
    ? new ErroApi(status, { erro: 'sem conexão com o servidor' })
    : new ErroApi(status, { erro: 'sem resposta do servidor: pode já ter sido salvo. Confira antes de enviar de novo' }, true)

/** Chama `/api`. Um 401 fora da entrada significa sessão vencida e reabre a tela de entrar. */
export async function api<T = void>(metodo: string, rota: string, corpo?: unknown, sinal?: AbortSignal): Promise<T> {
  // Imagem vai crua. Reenviar não duplica nada visível (o que sobra some em 24 h) e quem envia
  // já vê o andamento e pode cancelar, então não há aviso de demora.
  const arquivo = corpo instanceof Blob
  const leitura = arquivo || repetivel(metodo, rota)
  const corte = new AbortController()
  sinal?.addEventListener('abort', () => corte.abort())
  let lenta = false
  const relogio = arquivo ? undefined : setTimeout(() => {
    lenta = true
    if (leitura) leiturasLentas.add(corte)
    else gravacoesLentas++
    avisar()
  }, DEMORA)
  let r: Response
  let dados: any
  try {
    r = await fetch(`/api${rota}`, {
      method: metodo,
      signal: corte.signal,
      headers: {
        ...(metodo !== 'GET' && csrf ? { 'x-csrf': csrf } : {}),
        ...(corpo === undefined ? {} : { 'content-type': arquivo ? 'application/octet-stream' : 'application/json' }),
      },
      body: corpo === undefined ? undefined : arquivo ? corpo : JSON.stringify(corpo),
    })
    dados = r.status === 204 ? undefined : await r.json().catch(() => ({}))
  } catch {
    throw corte.signal.aborted ? new ErroApi(0, { erro: 'cancelado' }) : semResposta(leitura)
  } finally {
    clearTimeout(relogio)
    if (lenta) {
      if (leitura) leiturasLentas.delete(corte)
      else gravacoesLentas--
      avisar()
    }
  }
  if (corte.signal.aborted) throw new ErroApi(0, { erro: 'cancelado' })
  if (r.ok) return dados as T
  // Em /sessao/confirmar o 401 é senha errada; quem chama confere se a sessão ainda vale.
  if (r.status === 401 && !rota.startsWith('/sessao')) aoVencer()
  // 502 e 504 vêm do proxy: a API pode ter recebido e gravado.
  if (r.status === 502 || r.status === 504) throw semResposta(leitura, r.status)
  throw new ErroApi(r.status, dados)
}

const CAMPOS: Record<string, string> = { titulo: 'título', conteudo: 'conteúdo', resumo: 'motivo', rotulo: 'rótulo', tipo: 'tipo', grupo_leitura: 'grupo' }

/** Frase para a pessoa. Nunca repete o que foi digitado. */
export function explicar(e: unknown): string {
  if (!(e instanceof ErroApi)) return 'algo falhou'
  if (e.status === 422 && e.corpo.campo === 'grupo_segredo') return 'Escolha quem pode ver a senha.'
  if (e.status === 422 && e.corpo.campo) {
    const campo = CAMPOS[e.corpo.campo] ?? e.corpo.campo
    return e.corpo.motivo === 'chave'
      ? `O campo ${campo} parece conter uma chave ou token de acesso. Tire do texto e guarde no cofre, num bloco Senha.`
      : `O campo ${campo} parece conter uma senha cadastrada. Tire a senha e use o marcador do segredo.`
  }
  if (e.status === 429) return 'Muitas tentativas. Espere até 15 minutos antes de tentar de novo. Nada do que você digitou foi perdido.'
  if (e.status === 401) return 'A sessão venceu. Entre de novo e repita a ação.'
  if (e.status === 403) return 'Sem permissão para isto.'
  if (e.status === 404) return 'Não encontrado.'
  return e.message.charAt(0).toUpperCase() + e.message.slice(1) + '.'
}
