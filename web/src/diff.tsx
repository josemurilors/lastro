export type Trecho = { op: 'igual' | 'removido' | 'inserido'; texto: string }
export type Bloco = { mudou: boolean; trechos: Trecho[] }

type Op = [Trecho['op'], string]

/** Maior subsequência comum; devolve a edição de `a` para `b`. */
function lcs(a: string[], b: string[]): Op[] {
  let ini = 0
  while (ini < a.length && ini < b.length && a[ini] === b[ini]) ini++
  let fim = 0
  while (fim < a.length - ini && fim < b.length - ini && a[a.length - 1 - fim] === b[b.length - 1 - fim]) fim++
  const x = a.slice(ini, a.length - fim)
  const y = b.slice(ini, b.length - fim)
  const meio: Op[] = []
  // shortcut: tabela O(n·m); acima de 4 milhões de células mostra o trecho inteiro como trocado.
  if (x.length * y.length > 4e6) {
    meio.push(...x.map((t): Op => ['removido', t]), ...y.map((t): Op => ['inserido', t]))
  } else {
    const n = y.length + 1
    const c = new Uint32Array((x.length + 1) * n)
    for (let i = x.length - 1; i >= 0; i--)
      for (let j = y.length - 1; j >= 0; j--)
        c[i * n + j] = x[i] === y[j] ? c[(i + 1) * n + j + 1] + 1 : Math.max(c[(i + 1) * n + j], c[i * n + j + 1])
    let i = 0
    let j = 0
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) meio.push(['igual', x[i++]]), j++
      else if (i < x.length && (j === y.length || c[(i + 1) * n + j] >= c[i * n + j + 1])) meio.push(['removido', x[i++]])
      else meio.push(['inserido', y[j++]])
    }
  }
  const igual = (t: string): Op => ['igual', t]
  return [...a.slice(0, ini).map(igual), ...meio, ...a.slice(a.length - fim).map(igual)]
}

/** Diff no navegador, no mesmo formato da API, para texto que ainda não foi salvo. */
export function comparar(antes: string, depois: string): Bloco[] {
  const linhas = (t: string) => t.match(/[^\n]*\n|[^\n]+$/g) ?? []
  const blocos: Bloco[] = []
  let velho = ''
  let novo = ''
  let igual = ''
  const fechar = () => {
    if (velho || novo) {
      const palavras = (t: string) => t.match(/\s+|[^\s]+/g) ?? []
      const trechos: Trecho[] = []
      for (const [op, texto] of lcs(palavras(velho), palavras(novo))) {
        const ultimo = trechos.at(-1)
        if (ultimo?.op === op) ultimo.texto += texto
        else trechos.push({ op, texto })
      }
      blocos.push({ mudou: true, trechos })
      velho = novo = ''
    }
  }
  const fecharIgual = () => {
    if (igual) blocos.push({ mudou: false, trechos: [{ op: 'igual', texto: igual }] })
    igual = ''
  }
  for (const [op, linha] of lcs(linhas(antes), linhas(depois))) {
    if (op === 'igual') {
      fechar()
      igual += linha
    } else {
      fecharIgual()
      if (op === 'removido') velho += linha
      else novo += linha
    }
  }
  fechar()
  fecharIgual()
  return blocos
}

type Linha = { marca: ' ' | '+' | '−' | '⋯'; partes: Trecho[] }

/** Separa um lado de um bloco alterado em linhas, guardando quais palavras mudaram. */
function lado(trechos: Trecho[], fora: Trecho['op']): Trecho[][] {
  const linhas: Trecho[][] = [[]]
  for (const t of trechos) {
    if (t.op === fora) continue
    t.texto.split('\n').forEach((texto, i) => {
      if (i) linhas.push([])
      if (texto) linhas.at(-1)!.push({ op: t.op, texto })
    })
  }
  if (!linhas.at(-1)!.length) linhas.pop()
  return linhas
}

function emLinhas(blocos: Bloco[]): Linha[] {
  return blocos.flatMap((b, i): Linha[] => {
    if (b.mudou)
      return [
        ...lado(b.trechos, 'inserido').map((partes): Linha => ({ marca: '−', partes })),
        ...lado(b.trechos, 'removido').map((partes): Linha => ({ marca: '+', partes })),
      ]
    const l = b.trechos[0].texto.replace(/\n$/, '').split('\n')
    const contexto = (t: string): Linha => ({ marca: ' ', partes: t ? [{ op: 'igual', texto: t }] : [] })
    const antes = i ? 3 : 0
    const depois = i < blocos.length - 1 ? 3 : 0
    if (l.length <= antes + depois + 1) return l.map(contexto)
    const pulo: Linha = { marca: '⋯', partes: [{ op: 'igual', texto: `${l.length - antes - depois} linhas iguais` }] }
    return [...l.slice(0, antes).map(contexto), pulo, ...l.slice(l.length - depois).map(contexto)]
  })
}

/** O momento rico da interface. `+`/`−` e `ins`/`del` dizem o que a cor também diz. */
export function Diff({ blocos, limite }: { blocos: Bloco[]; limite?: number }) {
  if (!blocos.some((b) => b.mudou)) return <p className="discreto">Sem diferença no conteúdo.</p>
  let linhas = emLinhas(blocos)
  // Na prévia do feed, o contexto distante do primeiro corte não interessa.
  if (limite) linhas = linhas.filter((l) => l.marca !== '⋯')
  const resto = limite ? linhas.length - limite : 0
  if (resto > 0) linhas = linhas.slice(0, limite)
  return (
    <div className="diff">
      {linhas.map((l, i) => (
        <div key={i} className={l.marca === '+' ? 'linha entrou' : l.marca === '−' ? 'linha saiu' : 'linha'}>
          <span>{l.marca}</span>
          <span>
            {l.partes.map((p, j) =>
              p.op === 'inserido' ? <ins key={j}>{p.texto}</ins> : p.op === 'removido' ? <del key={j}>{p.texto}</del> : <span key={j}>{p.texto}</span>,
            )}
            {!l.partes.length && ' '}
          </span>
        </div>
      ))}
      {resto > 0 && <div className="linha"><span>⋯</span><span>mais {resto} linhas</span></div>}
    </div>
  )
}
