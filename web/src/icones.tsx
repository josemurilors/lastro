const TRACOS = {
  buscar: 'M7 12a5 5 0 1 0 0-10 5 5 0 0 0 0 10zM11 11l3 3',
  menu: 'M2.5 4h11M2.5 8h11M2.5 12h11',
  nova: 'M8 3v10M3 8h10',
  editar: 'M10.5 2.5l3 3L6 13l-3.5.5L3 10z',
  historico: 'M2.5 8a5.5 5.5 0 1 0 1.8-4M2.5 2.5V5H5M8 5v3l2 1.5',
  comparar: 'M5 2v12M11 2v12M2.5 5h5M8.5 11h5M11 8.5v5',
  mais: 'M3 7.5v1M8 7.5v1M13 7.5v1',
  teclado: 'M2 4.5h12v7H2zM4.5 7h.01M8 7h.01M11.5 7h.01M5 9.5h6',
  chave: 'M6 13a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM8 8l5-5M11 5l2 2',
  sair: 'M7 2.5H3v11h4M7 8h7M11 5l3 3-3 3',
  lateral: 'M2.5 3h11v10h-11zM10 3v10',
  fechar: 'M4 4l8 8M12 4l-8 8',
  seta: 'M6 3.5L10.5 8 6 12.5',
  acima: 'M4 10l4-4 4 4',
  abaixo: 'M4 6l4 4 4-4',
  inicio: 'M2.5 7.5L8 3l5.5 4.5V13h-11z',
  segredos: 'M4 7h8v6H4zM5.5 7V5a2.5 2.5 0 0 1 5 0v2',
  pessoas: 'M8 8a2.75 2.75 0 1 0 0-5.5A2.75 2.75 0 0 0 8 8zM3 13.5c.5-2.5 2.5-3.5 5-3.5s4.5 1 5 3.5',
  registros: 'M4 2.5h8v11H4zM6 5.5h4M6 8h4M6 10.5h2.5',
  tema: 'M8 13.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11zM8 2.5v11M8 5h4M8 8h5M8 11h4',
  canal: 'M2.5 4.5h4l1.5 2h5.5v6h-11z',
  pagina: 'M4 2h5l3 3v9H4zM9 2v3h3',
  // Ramos: uma pessoa e um conjunto de nós ligados, para não depender só da cor.
  humano: 'M8 7a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM3.5 14v-1c0-2.2 2-3.5 4.5-3.5s4.5 1.3 4.5 3.5v1',
  ia: 'M4 4h.01M12 4h.01M8 12h.01M4 4h8M4 4l4 8 4-8',
}

export type NomeDeIcone = keyof typeof TRACOS

/** Ícone desenhado em código, sempre decorativo: o nome acessível vem do controle. */
export function Icone({ n }: { n: NomeDeIcone }) {
  return (
    <svg className="icone" viewBox="0 0 16 16" aria-hidden="true">
      <path d={TRACOS[n]} />
    </svg>
  )
}

export function Cadeado() {
  return (
    <svg className="cadeado" width="12" height="12" viewBox="0 0 12 12" role="img" aria-label="restrito">
      <path d="M3 5V3.5a3 3 0 0 1 6 0V5h1v6H2V5zm1.5 0h3V3.5a1.5 1.5 0 0 0-3 0z" fill="currentColor" />
    </svg>
  )
}
