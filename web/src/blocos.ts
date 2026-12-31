/**
 * O que se guarda é Markdown. Cada bloco leva o trecho original em `bruto`, então juntar os
 * trechos devolve o texto idêntico; só o bloco que a pessoa muda é gerado de novo.
 */
export type Campo = { nome: string; valor: string }
export type Bloco =
  | { tipo: 'texto'; texto: string; bruto: string }
  | { tipo: 'campos'; campos: Campo[]; bruto: string }
  /** `marcador` é o `{{secret:id}}` já guardado; `valor`, o que ainda vai para o cofre. */
  | { tipo: 'senha'; nome: string; valor: string; marcador: string; bruto: string }
  | { tipo: 'codigo'; linguagem: string; codigo: string; bruto: string }
  /** `id` vazio: envio não terminado, que não entra no Markdown. */
  | { tipo: 'imagem'; id: string; alt: string; bruto: string }

const CERCA = /^(`{3,}|~{3,})([^`\n]*?)[ \t\r]*$/
const SENHA = /^([^\s:|{}`#>*\-][^:|{}\n]{0,59}): (\{\{secret:[0-9a-f]{8}\}\}|\|\|(?:(?!\|\|).)+\|\|)[ \t\r]*$/
const CAMPO = /^([^\s:|`#>*\-][^:|\n]{0,39}): +([^\s](?:.*[^\s])?)[ \t\r]*$/
// Só a linha que é a imagem e nada mais vira bloco.
const IMAGEM = /^!\[((?:\\.|[^\\[\]])*)\]\(anexo:([0-9a-f]{32})\)[ \t\r]*$/
export const NOME_DE_SENHA = /(senha|pin\b|password|chave)/i

const linhasDe = (s: string) => s.match(/[^\n]*\n|[^\n]+$/g) ?? []
const semFim = (l: string) => l.replace(/\n$/, '')

/** Divide o Markdown em blocos. O que não for reconhecido fica num bloco de Texto, intacto. */
export function analisar(md: string): Bloco[] {
  const linhas = linhasDe(md)
  const blocos: Bloco[] = []
  const fechaCerca = (i: number, cerca: string) => {
    for (let j = i + 1; j < linhas.length; j++) {
      const l = semFim(linhas[j]).replace(/[ \t\r]+$/, '')
      if (l.startsWith(cerca) && l === cerca[0].repeat(l.length)) return j
    }
    return -1
  }
  let texto = ''
  const fecharTexto = () => {
    if (texto) blocos.push({ tipo: 'texto', texto: texto.replace(/\n+$/, ''), bruto: texto })
    texto = ''
  }
  for (let i = 0; i < linhas.length; i++) {
    const l = semFim(linhas[i])
    const cerca = CERCA.exec(l)
    const senha = SENHA.exec(l)
    const imagem = IMAGEM.exec(l)
    if (cerca) {
      const fim = fechaCerca(i, cerca[1])
      if (fim < 0) {
        texto += linhas.slice(i).join('')
        break
      }
      fecharTexto()
      blocos.push({ tipo: 'codigo', linguagem: cerca[2], codigo: semFim(linhas.slice(i + 1, fim).join('')), bruto: linhas.slice(i, fim + 1).join('') })
      i = fim
    } else if (imagem) {
      fecharTexto()
      blocos.push({ tipo: 'imagem', alt: imagem[1].replace(/\\([\\[\]`<])/g, '$1'), id: imagem[2], bruto: linhas[i] })
    } else if (senha) {
      fecharTexto()
      const guardada = senha[2].startsWith('{{')
      blocos.push({ tipo: 'senha', nome: senha[1], valor: guardada ? '' : senha[2].slice(2, -2), marcador: guardada ? senha[2] : '', bruto: linhas[i] })
    } else if (CAMPO.test(l)) {
      fecharTexto()
      const [, nome, valor] = CAMPO.exec(l)!
      const ultimo = blocos.at(-1)
      // Linhas seguidas formam um bloco só; uma linha em branco no meio separa.
      if (ultimo?.tipo === 'campos' && !/\n[ \t\r]*\n$/.test(ultimo.bruto)) {
        ultimo.campos.push({ nome, valor })
        ultimo.bruto += linhas[i]
      } else blocos.push({ tipo: 'campos', campos: [{ nome, valor }], bruto: linhas[i] })
    } else if (!l.trim() && !texto && blocos.length) {
      blocos.at(-1)!.bruto += linhas[i]
    } else texto += linhas[i]
  }
  fecharTexto()
  return blocos
}

/** Markdown de um bloco editado, sem a linha em branco que o separa do próximo. */
export function gerar(b: Bloco): string {
  if (b.tipo === 'texto') return b.texto
  // Colchete, crase e `<` na descrição não podem desmontar a imagem.
  if (b.tipo === 'imagem') return b.id ? `![${b.alt.replace(/[\\[\]`<]/g, '\\$&')}](anexo:${b.id})` : ''
  if (b.tipo === 'campos') return b.campos.filter((c) => c.nome || c.valor).map((c) => `${c.nome}: ${c.valor}`).join('\n')
  if (b.tipo === 'senha') return `${b.nome || 'Senha'}: ${b.valor ? `||${b.valor}||` : b.marcador}`
  let cerca = '```'
  while (b.codigo.includes(cerca)) cerca += '`'
  return `${cerca}${b.linguagem}\n${b.codigo}\n${cerca}`
}

export function serializar(blocos: Bloco[]): string {
  return blocos.map((b, i) => (i < blocos.length - 1 && b.bruto && !b.bruto.endsWith('\n') ? `${b.bruto}\n\n` : b.bruto)).join('')
}

/** Aplica a mudança e regenera o trecho, mantendo o espaço que vinha depois. */
export function mudar<B extends Bloco>(b: B, parte: Partial<B>): B {
  const novo = { ...b, ...parte }
  const cauda = /\n*$/.exec(b.bruto)![0]
  const corpo = gerar(novo)
  return { ...novo, bruto: corpo ? corpo + (cauda || '\n\n') : '' }
}

/** Índices das linhas como `Senha: abc`, sem `||`, fora de código: avisar antes de salvar. */
export function suspeitas(md: string): number[] {
  const achadas: number[] = []
  let cerca = ''
  md.split('\n').forEach((l, i) => {
    const m = /^\s*(`{3,}|~{3,})/.exec(l)
    if (m) cerca = cerca ? (m[1][0] === cerca ? '' : cerca) : m[1][0]
    else if (!cerca) {
      const c = /^\s*(?:[-*]\s+)?([^:]{1,40}):\s*(\S.*)$/.exec(l)
      if (c && !IMAGEM.test(l) && NOME_DE_SENHA.test(c[1]) && !/^(\{\{secret:|\|\|)/.test(c[2])) achadas.push(i)
    }
  })
  return achadas
}

/** Envolve em `||` o valor da linha `n`. */
export function esconder(md: string, n: number): string {
  return md
    .split('\n')
    .map((l, i) => (i === n ? l.replace(/(:\s*)(\S.*?)(\s*)$/, '$1||$2||$3') : l))
    .join('\n')
}

/** Texto colado que já é uma ficha: duas ou mais linhas `Campo: valor`. */
export function pareceFicha(texto: string): boolean {
  return texto.split('\n').filter((l) => CAMPO.test(l) || SENHA.test(l)).length >= 2
}

/** Blocos de uma ficha colada; linha com nome de senha vira bloco de Senha, à vista para conferir. */
export function deFicha(texto: string): Bloco[] {
  return analisar(texto.replace(/\r/g, '')).flatMap((b): Bloco[] => {
    if (b.tipo !== 'campos' || !b.campos.some((c) => NOME_DE_SENHA.test(c.nome))) return [b]
    const novos: Bloco[] = []
    for (const c of b.campos) {
      const ultimo = novos.at(-1)
      if (NOME_DE_SENHA.test(c.nome)) novos.push(mudar({ tipo: 'senha', nome: c.nome, valor: c.valor, marcador: '', bruto: '' }, {}))
      else if (ultimo?.tipo === 'campos') novos[novos.length - 1] = mudar(ultimo, { campos: [...ultimo.campos, c] })
      else novos.push(mudar({ tipo: 'campos', campos: [c], bruto: '' }, {}))
    }
    return novos
  })
}

/**
 * O que o servidor vai trocar por senha, para mostrar antes de enviar. `null`: há `||` sem par e o
 * envio será recusado. Mesma regra de `crates/core/src/ocultos.rs`.
 */
export function vaoParaOCofre(md: string): { nome: string; valor: string }[] | null {
  const achados: { nome: string; valor: string }[] = []
  let cerca = ''
  for (const linha of md.split('\n')) {
    const m = /^\s*(`{3}|~{3})/.exec(linha)
    if (m) {
      cerca = cerca ? (m[1][0] === cerca ? '' : cerca) : m[1][0]
      continue
    }
    if (cerca) continue
    const barras = [...linha.matchAll(/\|\|/g)].map((b) => b.index)
    let depois = 0
    for (let i = 0; i < barras.length; i++) {
      const a = barras[i]
      const b = barras[i + 1]
      const cru = b === undefined ? '' : linha.slice(a + 2, b)
      const valor = cru.trim()
      const noCodigo = (linha.slice(0, a).split('`').length - 1) % 2 === 1
      if (valor && !(noCodigo && valor !== cru)) {
        achados.push({ nome: linha.slice(depois, a).replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, ''), valor })
        depois = b! + 2
        i++
      } else {
        const grudado = (c: string | undefined) => !!c && !/[\s|]/.test(c)
        if (!noCodigo && grudado(linha[a - 1]) !== grudado(linha[a + 2])) return null
      }
    }
  }
  return achados
}

/** Gera âncoras na ordem de leitura, inclusive entre blocos Markdown distintos. */
export function idsDeSecao(titulos: string[]) {
  const proximos = new Map<string, number>()
  return titulos.map((titulo) => {
    const base = titulo.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'secao'
    let id = base
    let n = proximos.get(base) ?? 2
    while (proximos.has(id)) id = `${base}-${n++}`
    proximos.set(id, 2)
    proximos.set(base, n)
    return id
  })
}
