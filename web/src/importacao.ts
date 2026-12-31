/** As operações da prévia de um livro. Sem tela nem rede, para o `node --test` alcançar. */

export type Capitulo = {
  origem: number; titulo: string; descricao: string; bytes: number; comeco: string
  secoes: { secao: number; titulo: string }[]; avisos: string[]; retiradas: { linha: number; motivo: string }[]
}
export type Importacao = {
  id: string; arquivo: string; sha256: string; estado: 'convertendo' | 'pronta' | 'falhou'; erro: string | null
  previa: { titulo: string | null; autor: string | null; avisos: string[]; capitulos: Capitulo[] } | null
  mesmo_arquivo: { grupo: string; canal: string; canal_id: number }[]
}

/** O que a pessoa mudou num capítulo. `dividir` vai de seção para o nome digitado ('' mantém o do livro). */
export type Escolha = { fora?: boolean; titulo?: string; descricao?: string; juntar?: boolean; dividir?: Record<number, string> }
export type Edicoes = Record<number, Escolha>
type Item = { origem: number; titulo?: string; descricao?: string; juntar?: true; dividir?: { secao: number; titulo?: string }[] }

/**
 * O `capitulos` de `aplicar`: os marcados, em ordem de origem, só com o que mudou e nunca com o
 * texto. `juntar` sem capítulo marcado antes é ignorado, porque o servidor recusaria.
 */
export function montar(capitulos: Capitulo[], edicoes: Edicoes): Item[] {
  const itens: Item[] = []
  for (const c of [...capitulos].sort((a, b) => a.origem - b.origem)) {
    const e = edicoes[c.origem] ?? {}
    if (e.fora) continue
    const item: Item = { origem: c.origem }
    if (e.juntar && itens.length) item.juntar = true
    // Juntado não tem nome nem descrição próprios: o texto vai para a página anterior.
    else {
      const titulo = e.titulo?.trim()
      if (titulo && titulo !== c.titulo) item.titulo = titulo
      if (e.descricao !== undefined && e.descricao.trim() !== c.descricao) item.descricao = e.descricao.trim()
    }
    const cortes = Object.entries(e.dividir ?? {})
      .map(([secao, nome]) => ({ secao: Number(secao), ...(nome.trim() ? { titulo: nome.trim() } : {}) }))
      .sort((a, b) => a.secao - b.secao)
    if (cortes.length) item.dividir = cortes
    itens.push(item)
  }
  return itens
}
