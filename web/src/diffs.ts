import { api, type Documento } from './api'
import { type Bloco, comparar } from './diff'

/** Diff entre duas revisões. `de = 0` compara com o vazio: a criação do documento. */
export async function buscarDiff(id: number | string, de: number, ate: number): Promise<Bloco[]> {
  if (de > 0) return (await api<{ blocos: Bloco[] }>('GET', `/documentos/${id}/diff?de=${de}&ate=${ate}`)).blocos
  return comparar('', (await api<Documento>('GET', `/documentos/${id}/revisoes/${ate}`)).conteudo)
}
