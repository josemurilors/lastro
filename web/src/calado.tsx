/** Letreiro e algarismos de calado: a marca pintada no casco, em traço próprio, sem fonte nova. */
const O = 'M4 2H6L8 4V12L6 14H4L2 12V4Z'
const TRACOS: Record<string, string> = {
  0: O,
  1: 'M3 4.5L5.5 2V15.3',
  2: 'M2 4L4 2H6L8 4V6.5L2.5 14H8.5',
  3: 'M2 4L4 2H6L8 4V6L6 8L8 10V12L6 14H4L2 12M4 8H6',
  4: 'M6.5 15.3V0.7M6.5 2L2 10.5H8.8',
  5: 'M8 2H2V7.5H6L8 9.5V12L6 14H4L2 12',
  6: 'M7 2H4.5L2 5V12L4 14H6L8 12V9.5L6 7.5H2',
  7: 'M1.5 2H8L4.2 15.3',
  8: 'M4 2H6L8 4V6L6 8L8 10V12L6 14H4L2 12V10L4 8L2 6V4ZM4 8H6',
  9: 'M3 14H5.5L8 11V4L6 2H4L2 4V6.5L4 8.5H8',
  L: 'M2 0.7V14H8.5',
  A: 'M2 15.3V5L5 2L8 5V15.3M2 9.5H8',
  S: 'M8 4L6 2H4L2 4V6L4 8H6L8 10V12L6 14H4L2 12',
  T: 'M1.2 2H8.8M5 2V15.3',
  R: 'M2 15.3V2H6L8 4V6.5L6 8.5H2M5.3 8.5L8 15.3',
  O,
}
const PASSO = 10.5

function Tracos({ texto }: { texto: string }) {
  return [...texto].map((c, i) => <path key={i} d={TRACOS[c]} transform={`translate(${i * PASSO} 0)`} />)
}

/** Sempre decorativo: o texto de verdade fica ao lado. */
export function Calado({ texto }: { texto: string }) {
  return (
    <svg className="calado" viewBox={`0 0 ${texto.length * PASSO - 0.5} 16`} aria-hidden="true">
      <Tracos texto={texto} />
    </svg>
  )
}

const MARCAS = [8, 7, 6, 5, 4, 3]

/**
 * O costado visto de perto. Desce até a linha d'água conforme os campos ganham texto; quem move é
 * o CSS (`:valid`), então nada do que se digita passa por aqui.
 */
export function Casco() {
  return (
    <svg className="casco" viewBox="0 0 800 900" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <g className="casco-chapa">
        <rect className="costado" y="-300" width="800" height="860" />
        <rect className="faixa-agua" y="560" width="800" height="12" />
        <rect className="fundo-casco" y="572" width="800" height="600" />
        <path className="emendas" d="M0 60H800M0 222H800M0 470H800M0 690H800M0 850H800M250 -300V60M560 60V222M170 222V470M430 470V560M300 572V690M610 690V850" />
        <g className="calado" transform="translate(70 262) scale(10.4)">
          <Tracos texto="LASTRO" />
        </g>
        {MARCAS.map((n, i) => (
          <g key={n} className="calado" transform={`translate(650 ${508 + i * 76}) scale(2.4)`}>
            <Tracos texto={String(n)} />
            <path d="M14 14H30" />
          </g>
        ))}
      </g>
      <path className="agua" d="M0 648C70 640 130 640 200 647S330 656 400 648S530 640 600 647S730 656 800 648V1300H0Z" />
      <path className="lamina" d="M0 648C70 640 130 640 200 647S330 656 400 648S530 640 600 647S730 656 800 648" />
    </svg>
  )
}

/** Entrar, criar conta e escolher a primeira senha. */
export function Entrada({ children }: { children: React.ReactNode }) {
  return (
    <main className="entrar">
      <Casco />
      <div className="entrar-corpo">{children}</div>
    </main>
  )
}
