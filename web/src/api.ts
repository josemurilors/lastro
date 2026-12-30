export type Autor = { nome: string; login: string; ativo: boolean }
export type Eu = { login: string; nome: string; tipo: 'local' | 'pessoa'; grupos: string[]; admin: boolean; csrf: string }
export type Item = { id: number; tipo: string; canal_id: number; espaco: 'humano' | 'hermes'; titulo: string; arquivado_em: string | null; atualizado_em: string; autor: Autor }
export type Documento = {
  id: number; tipo: string; canal_id: number; espaco: string; arquivado_em: string | null; numero: number; titulo: string
  conteudo: string; resumo: string; criada_em: string; autor: Autor
  links: { texto: string; destino_id: number | null }[]
}
export type Revisao = { numero: number; titulo: string; resumo: string; linhas_mais: number; linhas_menos: number; restaurada_de: number | null; criada_em: string; expurgada: boolean; autor: Autor }
export type Evento = { seq: number; quando: string; acao: string; documento_id?: number; canal_id?: number; numero?: number; titulo?: string; resumo?: string; linhas_mais?: number; linhas_menos?: number; segredo_id?: string; rotulo?: string; autor?: Autor }
export type Segredo = { id: string; rotulo: string; tipo: string; grupo_leitura: string; trocado_em: string; protegida: boolean; alterado_por: Autor }
export type Guardado = Achado & { id?: string; placeholder?: string; protegida: boolean }

export type Canal = { id: number; nome: string; espaco: 'humano' | 'hermes'; ordem: number; grupo_leitura: string | null; arquivado_em: string | null; restrito: boolean; informacoes: number }
export type Categoria = { id: number; nome: string; ordem: number; grupo_leitura: string | null; arquivada_em: string | null; canais: Canal[] }
export type Informacao = { id: number; tipo: string; numero: number; titulo: string; conteudo: string; criado_em: string; atualizado_em: string; autor: Autor; editor: Autor }
export type Achado = { encontrada_em: { documento_id: number; numeros: number[] }[]; encontrada_em_outros: number }
export type Salvo = { id?: number; numero: number; segredos: (Achado & { id: string; protegida: boolean })[] }

export class ErroApi extends Error {
  constructor(public status: number, public corpo: { erro?: string; campo?: string; atual?: Documento }) {
    super(corpo.erro ?? `erro ${status}`)
  }
}

let csrf = ''
let aoVencer = () => {}
export function sessao(token: string, vencida?: () => void) {
  csrf = token
  if (vencida) aoVencer = vencida
}

/** Chama `/api`. Um 401 fora da entrada significa sessão vencida e reabre a tela de entrar. */
export async function api<T = void>(metodo: string, rota: string, corpo?: unknown): Promise<T> {
  let r: Response
  try {
    r = await fetch(`/api${rota}`, {
      method: metodo,
      headers: {
        ...(metodo !== 'GET' && csrf ? { 'x-csrf': csrf } : {}),
        ...(corpo === undefined ? {} : { 'content-type': 'application/json' }),
      },
      body: corpo === undefined ? undefined : JSON.stringify(corpo),
    })
  } catch {
    throw new ErroApi(0, { erro: 'sem conexão com o servidor' })
  }
  if (r.status === 204) return undefined as T
  const dados = await r.json().catch(() => ({}))
  if (r.ok) return dados as T
  // Em /sessao/confirmar o 401 é senha errada; quem chama confere se a sessão ainda vale.
  if (r.status === 401 && !rota.startsWith('/sessao')) aoVencer()
  throw new ErroApi(r.status, dados)
}

const CAMPOS: Record<string, string> = { titulo: 'título', conteudo: 'conteúdo', resumo: 'motivo', rotulo: 'rótulo', tipo: 'tipo', grupo_leitura: 'grupo' }

/** Frase para a pessoa. Nunca repete o que foi digitado. */
export function explicar(e: unknown): string {
  if (!(e instanceof ErroApi)) return 'algo falhou'
  if (e.status === 422 && e.corpo.campo === 'grupo_segredo') return 'Escolha quem pode ver a senha.'
  if (e.status === 422 && e.corpo.campo)
    return `O campo ${CAMPOS[e.corpo.campo] ?? e.corpo.campo} parece conter uma senha cadastrada. Tire a senha e use o marcador do segredo.`
  if (e.status === 429) return 'Muitas tentativas. Espere até 15 minutos antes de tentar de novo. Nada do que você digitou foi perdido.'
  if (e.status === 401) return 'A sessão venceu. Entre de novo e repita a ação.'
  if (e.status === 403) return 'Sem permissão para isto.'
  if (e.status === 404) return 'Não encontrado.'
  return e.message.charAt(0).toUpperCase() + e.message.slice(1) + '.'
}
