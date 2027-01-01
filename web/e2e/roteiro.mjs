// Roteiro das telas num navegador de verdade. Rodar por testes/telas.sh.
import assert from 'node:assert/strict'
import AxeBuilder from '@axe-core/playwright'
import { chromium } from 'playwright'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { crc32, deflateSync } from 'node:zlib'

const { URL: BASE, LOGIN, SENHA, NOVA_SENHA, CAPTURAS } = process.env
const SEGREDO = 'Cabo-Azul-7719'
const LARGURAS = [[1440, 900], [1024, 768], [390, 844]]
const problemas = []
const esperados = new Map()
const contrasteIncerto = new Set()
let quedaProvocada = false

const navegador = await chromium.launch()

async function sessao(extra) {
  const contexto = await navegador.newContext({ baseURL: BASE, ignoreHTTPSErrors: true, viewport: { width: 1440, height: 900 }, ...extra })
  await contexto.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: BASE })
  await contexto.addInitScript(() => addEventListener('securitypolicyviolation', (e) => console.error(`CSP: ${e.violatedDirective} ${e.blockedURI}`)))
  const pagina = await contexto.newPage()
  pagina.setDefaultTimeout(15_000)
  pagina.on('console', (m) => {
    if (m.type() !== 'error' && m.type() !== 'warning') return
    // O navegador anota toda resposta de erro; estas o roteiro provoca de propósito.
    const status = m.text().match(/status of (401|404|409|410|422|428|429|503)/)?.[1]
    if (status) esperados.set(status, (esperados.get(status) ?? 0) + 1)
    else if (quedaProvocada && m.text().includes('net::ERR_FAILED')) return
    else problemas.push(`console: ${m.text()}`)
  })
  pagina.on('pageerror', (e) => problemas.push(`exceção: ${e.message}`))
  contexto.on('request', (r) => {
    if (!r.url().startsWith(BASE) && !r.url().startsWith('data:')) problemas.push(`pedido a outro host: ${r.url()}`)
  })
  return pagina
}

const passo = (texto) => console.log(`ok   ${texto}`)
const botao = (p, name) => p.getByRole('button', { name, exact: true })
const ligacao = (p, name) => p.getByRole('link', { name, exact: true })
const campo = (p, name) => p.getByRole('textbox', { name, exact: true })
const lateral = (p) => p.getByRole('navigation', { name: 'Canais e seções' })
const centro = (p) => p.getByRole('main')
const no = (p, nome) => lateral(p).getByRole('treeitem', { name: nome, exact: true })
const titulo = (p, name) => p.getByRole('heading', { level: 1, name, exact: true })
const visivel = (l) => l.first().waitFor()
const formNovo = (p) => p.getByRole('form', { name: 'Nova página' })
const busca = (p) => p.getByRole('combobox', { name: 'Buscar páginas, canais e ações' })

async function irAoCanal(p, nome) {
  await lateral(p).getByRole('treeitem', { name: new RegExp(`^(restrito )?${nome}$`) }).click()
  await visivel(p.getByRole('heading', { level: 1, name: new RegExp(`${nome}$`) }))
}

/** Abre uma página pelo índice do canal em que se está. */
async function abrirPagina(p, nome) {
  await centro(p).getByRole('link', { name: nome, exact: true }).click()
  await visivel(titulo(p, nome))
}

async function novaPagina(p) {
  await centro(p).getByRole('button', { name: 'Nova página', exact: true }).click()
  await formNovo(p).waitFor()
  return formNovo(p)
}

async function publicar(p, nome, texto) {
  const form = await novaPagina(p)
  await campo(form, 'Título').fill(nome)
  await campo(form, 'Texto do bloco 1').fill(texto)
  await botao(form, 'Publicar').click()
  await visivel(titulo(p, nome))
}

async function entrar(p, senha = SENHA) {
  await campo(p, 'Usuário').fill(LOGIN)
  await p.getByLabel('Senha', { exact: true }).fill(senha)
  await botao(p, 'Entrar').click()
}

async function organizar(p, acao) {
  await botao(lateral(p), 'Organizar').click()
  await botao(p.getByRole('dialog', { name: 'Organizar grupos e canais' }), acao).click()
}

async function acessivel(p, tela) {
  const r = await new AxeBuilder({ page: p }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze()
  for (const v of r.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical'))
    problemas.push(`axe ${tela}: ${v.id} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 4).join('; ')})`)
  for (const v of r.incomplete.filter((v) => v.id === 'color-contrast'))
    for (const n of v.nodes) contrasteIncerto.add(n.any[0]?.data?.messageKey ?? 'sem motivo')
}

/** `parada`: esperar a rede sossegar antes; falso quando há pedido retido de propósito. */
async function capturar(p, tela, parada = true) {
  for (const [width, height] of LARGURAS) {
    await p.setViewportSize({ width, height })
    if (parada) await p.waitForLoadState('networkidle')
    const sobra = await p.evaluate(() =>
      [document.documentElement, ...document.querySelectorAll('.leitura, .nav, .contexto, .painel, dialog[open]')]
        .filter((e) => e.getClientRects().length && e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName))
    // Só as áreas rolam: algo que escapa delas estica a página e descola a navegação.
    if (await p.evaluate(() => document.querySelector('.casca') && document.documentElement.scrollHeight > innerHeight + 1))
      problemas.push(`a página inteira rola em ${tela} ${width}`)
    if (sobra.length) problemas.push(`rolagem lateral em ${tela} ${width}: ${sobra}`)
    await p.screenshot({ path: `${CAPTURAS}/${tela}-${width}.png` })
    // Com a barra de envio parada no meio, o axe mede só a fresta do controle que passa por baixo.
    await p.evaluate(() => {
      for (const e of [document.scrollingElement, document.querySelector('.leitura')]) if (e?.querySelector('.editor')) e.scrollTop = e.scrollHeight
    })
    await acessivel(p, `${tela} ${width}`)
  }
  await p.setViewportSize({ width: 1440, height: 900 })
}

/** Contraste WCAG entre texto e fundo de um elemento. O axe não mede controle desativado. */
function contraste(alvo) {
  return alvo.evaluate(async (e) => {
    await Promise.all(e.getAnimations().map((a) => a.finished))
    const tela = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
    const luz = (cor) => {
      tela.fillStyle = cor
      tela.fillRect(0, 0, 1, 1)
      const [r, g, b] = [...tela.getImageData(0, 0, 1, 1).data].map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4))
      return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    const estilo = getComputedStyle(e)
    const [a, b] = [luz(estilo.color), luz(estilo.backgroundColor)].sort((x, y) => y - x)
    return ((a + 0.05) / (b + 0.05)) * Number(estilo.opacity)
  })
}

/** Publicar e Cancelar na tela, e nenhum campo focado por Tab fica por baixo deles. */
async function envioSempreVisivel(p, form) {
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    await p.setViewportSize({ width, height })
    for (const nome of ['Publicar', 'Cancelar']) {
      const caixa = await botao(form, nome).boundingBox()
      assert.ok(caixa.y >= 0 && caixa.y + caixa.height <= height, `${nome} fora da tela em ${width}`)
    }
    await campo(form, 'Título').focus()
    for (const sentido of ['Tab', 'Shift+Tab']) {
      for (let i = 0; i < 24; i++) {
        await p.keyboard.press(sentido)
        const coberto = await p.evaluate(() => {
          const e = document.activeElement
          if (!e?.closest('.editor') || e.closest('.envio')) return null
          const c = e.getBoundingClientRect()
          const linha = e.closest('.editor').querySelector('.envio').getBoundingClientRect()
          return c.bottom > linha.top + 1 && c.top < linha.bottom ? (e.getAttribute('aria-label') ?? e.textContent) : null
        })
        assert.equal(coberto, null, `campo com foco coberto em ${width}: ${coberto}`)
      }
    }
  }
  await p.setViewportSize({ width: 1440, height: 900 })
}

async function confirmarSenha(p) {
  const confirmar = p.getByRole('dialog', { name: 'Confirme sua senha' })
  await confirmar.getByLabel('Senha', { exact: true }).fill(SENHA)
  await botao(confirmar, 'Confirmar').click()
  await confirmar.waitFor({ state: 'detached' })
}

/** O diálogo "Quem ganha e quem perde": devolve o texto dele e confirma, ou volta. */
async function confirmarPrevia(p, aceitar = true) {
  const previa = p.getByRole('dialog', { name: 'Quem ganha e quem perde' })
  await previa.waitFor()
  const texto = await previa.innerText()
  await botao(previa, aceitar ? 'Confirmar e salvar' : 'Voltar').click()
  await previa.waitFor({ state: 'detached' })
  return texto
}

/** Cancela o editor, aceitando descartar. */
async function descartar(p, form) {
  p.once('dialog', (d) => d.accept())
  await botao(form, 'Cancelar').click()
  await form.waitFor({ state: 'detached' })
}

async function semCofre(p) {
  await p.goto('/')
  await visivel(p.getByRole('heading', { name: 'Entrar no Lastro' }))
  const icone = p.locator('main img')
  assert.equal(await icone.getAttribute('alt'), '')
  await icone.evaluate((e) => e.decode()) // falha se a imagem não carregou
  const favicon = await p.locator('link[rel="icon"]').getAttribute('href')
  assert.equal(favicon, await icone.getAttribute('src'))
  assert.match((await p.request.get(favicon)).headers()['content-type'], /image\/svg/)
  await capturar(p, 'entrar')
  await entrar(p, 'errada')
  await visivel(p.getByText('Usuário ou senha não conferem.'))
  await entrar(p)
  await visivel(titulo(p, 'Início'))
  passo('entrar, com recusa de senha errada')

  await irAoCanal(p, 'geral')
  await capturar(p, 'canal-vazio')
  const form = await novaPagina(p)
  await campo(form, 'Título').fill('Roteador da recepção')
  await campo(form, 'Texto do bloco 1').fill('Acesso ||Sem-Cofre-123||')
  await visivel(form.getByText('vai para o cofre como senha'))
  await form.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  await botao(form, 'Publicar').click()
  await visivel(p.getByText('cofre indisponível'))
  assert.equal(await campo(form, 'Texto do bloco 1').inputValue(), 'Acesso ||Sem-Cofre-123||')
  await descartar(p, form)
  passo('sem cofre: senha entre || é recusada e o texto fica')

  await ligacao(lateral(p), 'Segredos').click()
  await visivel(p.getByRole('heading', { name: 'Segredos' }))
  await capturar(p, 'segredos-sem-cofre')
  passo('tela de segredos sem cofre')
}

/** PNG de 8×8 numa cor só, montado aqui: o roteiro não depende de arquivo de imagem. */
function png() {
  const parte = (tipo, dados) => {
    const b = Buffer.alloc(dados.length + 12)
    b.writeUInt32BE(dados.length, 0)
    b.write(tipo, 4)
    dados.copy(b, 8)
    b.writeUInt32BE(crc32(b.subarray(4, 8 + dados.length)), 8 + dados.length)
    return b
  }
  const cabecalho = Buffer.from([0, 0, 0, 8, 0, 0, 0, 8, 8, 2, 0, 0, 0])
  const linha = Buffer.from([0, ...Array(8).fill([180, 80, 40]).flat()])
  return Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), parte('IHDR', cabecalho), parte('IDAT', deflateSync(Buffer.concat(Array(8).fill(linha)))), parte('IEND', Buffer.alloc(0))])
}

/** Escolher, colar e arrastar; falha, cancelamento, publicar, ampliar e apagar de vez. */
async function imagens(p) {
  const arquivo = { name: 'rack.png', mimeType: 'image/png', buffer: png() }
  await irAoCanal(p, 'reforma')
  const form = await novaPagina(p)
  await campo(form, 'Título').fill('Foto do rack')
  await campo(form, 'Texto do bloco 1').fill('Antes da troca.')
  const escolher = form.locator('input[type=file]')
  await escolher.setInputFiles({ name: 'desenho.svg', mimeType: 'image/svg+xml', buffer: Buffer.from('<svg/>') })
  await visivel(form.getByText(/Só imagens PNG, JPEG ou WebP/))
  await visivel(form.getByText(/Confira se não há senha na imagem/))

  await p.route('**/api/anexos', (r) => r.fulfill({ status: 503, json: { erro: 'tratamento de imagens ocupado, tente de novo' } }))
  await escolher.setInputFiles(arquivo)
  const repetir = botao(form, 'Tentar de novo o envio do bloco 2')
  await repetir.waitFor()
  assert.ok(await botao(form, 'Publicar').isDisabled())
  await visivel(form.getByRole('status').filter({ hasText: '1 imagem não enviada' }))
  assert.equal(await campo(form, 'Texto do bloco 1').inputValue(), 'Antes da troca.')
  await p.unroute('**/api/anexos')
  await repetir.focus()
  await p.keyboard.press('Enter')
  await form.locator('[data-bloco] img').waitFor()

  // O pedido fica retido até o Cancelar.
  await p.route('**/api/anexos', () => {})
  await escolher.setInputFiles(arquivo)
  await visivel(form.getByRole('status').filter({ hasText: '1 imagem sendo enviada' }))
  await capturar(p, 'imagem-enviando', false)
  await botao(form, 'Cancelar o envio do bloco 3').click()
  await visivel(form.getByText('Envio cancelado.'))
  await p.unroute('**/api/anexos')
  await botao(form, 'Remover bloco 3').click()

  const bytes = [...arquivo.buffer]
  await p.evaluate(async (b) => navigator.clipboard.write([new ClipboardItem({ 'image/png': new Blob([new Uint8Array(b)], { type: 'image/png' }) })]), bytes)
  await campo(form, 'Descrição da imagem do bloco 2').focus()
  await p.keyboard.press('Control+V')
  await form.locator('[data-bloco] img').nth(1).waitFor()
  const solto = await p.evaluateHandle((b) => {
    const d = new DataTransfer()
    d.items.add(new File([new Uint8Array(b)], 'solta.png', { type: 'image/png' }))
    return d
  }, bytes)
  await form.dispatchEvent('drop', { dataTransfer: solto })
  await form.locator('[data-bloco] img').nth(2).waitFor()
  await campo(form, 'Descrição da imagem do bloco 2').fill('rack [antes]')
  await visivel(form.getByText(/^Sem descrição/))
  await botao(form, 'Publicar').click()
  await visivel(titulo(p, 'Foto do rack'))

  await botao(p, 'Editar').click()
  const edicao = p.getByRole('form', { name: 'Editar Foto do rack' })
  assert.equal(await campo(edicao, 'Descrição da imagem do bloco 2').inputValue(), 'rack [antes]')
  await botao(edicao, 'Cancelar').click()

  const imagem = centro(p).getByRole('button', { name: 'rack [antes]' })
  await imagem.focus()
  await p.keyboard.press('Enter')
  const grande = p.getByRole('dialog', { name: 'rack [antes]' })
  await grande.waitFor()
  await capturar(p, 'imagem-ampliada')
  await p.keyboard.press('Escape')
  await grande.waitFor({ state: 'detached' })
  assert.ok(await imagem.evaluate((e) => e === document.activeElement), 'o foco não voltou à imagem')

  await imagem.click()
  await botao(grande, 'Apagar de vez…').click()
  await campo(grande, 'Motivo').fill('senha à mostra')
  await botao(grande, 'Apagar de vez').click()
  const confirmar = p.getByRole('dialog', { name: 'Confirme sua senha' })
  const apagada = centro(p).getByText(/^imagem apagada por /)
  await confirmar.or(apagada).first().waitFor()
  if (await confirmar.count()) await confirmarSenha(p)
  await apagada.waitFor()
  passo('imagens: escolher, colar, arrastar, falha, cancelar, publicar, ampliar e apagar de vez')
}

async function completo(p) {
  await p.goto('/')
  await entrar(p)
  await visivel(titulo(p, 'Início'))

  await organizar(p, '+ Novo grupo')
  await campo(p, 'Nome').fill('Obras')
  await botao(p, 'Salvar').click()
  for (const nome of ['reforma', 'orçamentos']) {
    await organizar(p, 'Novo canal em Obras')
    await campo(p, 'Nome').fill(nome)
    if (nome === 'orçamentos') await capturar(p, 'admin-canal')
    await botao(p, 'Salvar').click()
    await p.getByRole('dialog').waitFor({ state: 'detached' })
  }
  await irAoCanal(p, 'orçamentos')
  await botao(p, 'Quem acessa').click()
  const acesso = p.getByRole('dialog', { name: 'Quem acessa #orçamentos' })
  await acesso.getByRole('radio', { name: 'Só quem eu escolher' }).check()
  await acesso.getByLabel('Dar acesso a').selectOption({ label: 'Equipe lastro-direcao' })
  await botao(acesso, 'Salvar').click()
  await confirmarSenha(p)
  await confirmarPrevia(p)
  await visivel(no(p, 'restrito orçamentos'))
  passo('criar grupo, canal aberto e canal restrito')

  await irAoCanal(p, 'reforma')
  let form = await novaPagina(p)
  await p.keyboard.type('Início da obra na sala 3')
  await p.keyboard.press('Enter')
  await p.keyboard.type('Desligar o rack antes.')
  await p.keyboard.press('Control+Enter')
  await visivel(titulo(p, 'Início da obra na sala 3'))
  await visivel(centro(p).getByText('Desligar o rack antes.'))
  passo('publicar pelo teclado com Ctrl+Enter')

  await irAoCanal(p, 'reforma')
  form = await novaPagina(p)
  await campo(form, 'Título').fill('Acesso ao roteador novo')
  await campo(form, 'Texto do bloco 1').fill('Painel pela rede interna.')
  await botao(form, '+ Campos').click()
  await campo(form, 'Nome do campo 1 do bloco 2').fill('IP')
  await campo(form, 'Valor do campo 1 do bloco 2').fill('10.0.0.1')
  await botao(form, '+ Senha').click()
  await form.getByLabel('Valor da senha do bloco 3').fill(SEGREDO)
  await botao(form, '+ Código').click()
  await campo(form, 'Código do bloco 4').fill('ping 10.0.0.1')
  await form.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  // Esc guarda o que foi escrito; "Nova página" volta para o mesmo lugar.
  await campo(form, 'Título').press('Escape')
  await form.waitFor({ state: 'detached' })
  await novaPagina(p)
  assert.equal(await campo(form, 'Código do bloco 4').inputValue(), 'ping 10.0.0.1')
  await botao(form, 'Remover bloco 1').click()
  await botao(form, 'Desfazer').click()
  await envioSempreVisivel(p, form)
  await campo(form, 'Título').focus()
  await capturar(p, 'canal-editor')
  await botao(form, 'Publicar').click()
  await visivel(titulo(p, 'Acesso ao roteador novo'))
  await visivel(centro(p).getByText('10.0.0.1'))
  await visivel(botao(p, 'Mostrar Senha · Acesso ao roteador novo'))
  assert.ok(!(await p.content()).includes(SEGREDO), 'senha apareceu na página')
  passo('publicar com Texto, Campos, Senha e Código')

  await irAoCanal(p, 'reforma')
  form = await novaPagina(p)
  await campo(form, 'Texto do bloco 1').focus()
  await p.evaluate(() => navigator.clipboard.writeText('Equipamento: nobreak\nPatrimônio: 7781\nSenha: Ficha-Colada-55'))
  await p.keyboard.press('Control+V')
  await visivel(form.getByLabel('Valor da senha do bloco 2'))
  await campo(form, 'Título').fill('Ficha do nobreak')
  await form.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  await botao(form, 'Publicar').click()
  await visivel(botao(p, 'Mostrar Senha · Ficha do nobreak'))
  passo('colar ficha separa os blocos')

  await irAoCanal(p, 'reforma')
  form = await novaPagina(p)
  const bloco = campo(form, 'Texto do bloco 1')
  await campo(form, 'Título').fill('Avisos de senha')
  await bloco.fill('a || b || c')
  await visivel(form.getByText('vai para o cofre como senha'))
  await bloco.fill('Senha: em-claro-123')
  await bloco.press('Control+Enter')
  await visivel(form.getByText('Parece senha em claro'))
  await bloco.fill(`Anotei a senha ${SEGREDO} aqui`)
  await bloco.press('Control+Enter')
  await visivel(p.getByRole('link', { name: 'Ir para Segredos' }))
  assert.equal(await bloco.inputValue(), `Anotei a senha ${SEGREDO} aqui`)
  await descartar(p, form)
  passo('aviso do que vai para o cofre, senha em claro e senha barrada')

  // A confirmação feita ao restringir o canal ainda vale: entrar de novo para vê-la pedida aqui.
  await botao(p, 'Sair').click()
  await entrar(p)
  await irAoCanal(p, 'reforma')
  await abrirPagina(p, 'Acesso ao roteador novo')
  await botao(p, 'Mostrar Senha · Acesso ao roteador novo').click()
  await confirmarSenha(p)
  await visivel(centro(p).getByText(SEGREDO))
  await botao(p, 'Esconder Senha · Acesso ao roteador novo').click()
  await botao(p, 'Copiar Senha · Acesso ao roteador novo').click()
  await visivel(centro(p).getByText('Copiado.'))
  assert.equal(await p.evaluate(() => navigator.clipboard.readText()), SEGREDO)
  const mostrar = botao(p, 'Mostrar Senha · Acesso ao roteador novo')
  const visivelNaAba = (v) => p.evaluate((v) => Object.defineProperty(document, 'hidden', { configurable: true, get: () => !v }), v)
  await visivelNaAba(false)
  await Promise.all([p.waitForResponse(/\/revelar$/), mostrar.click()])
  await p.locator('[aria-busy="true"]').waitFor({ state: 'detached' })
  await visivelNaAba(true)
  assert.equal(await centro(p).getByText(SEGREDO).count(), 0, 'senha aberta depois de trocar de aba')
  await visivel(mostrar)
  passo('mostrar e copiar o segredo guardado; trocar de aba no meio não a deixa aberta')

  await botao(p, 'Editar').click()
  const edicao = p.getByRole('form', { name: 'Editar Acesso ao roteador novo' })
  await campo(edicao, 'Valor do campo 1 do bloco 2').fill('10.0.0.2')
  await campo(edicao, 'Motivo da mudança (opcional)').fill('endereço mudou')
  await botao(edicao, 'Salvar').click()
  await visivel(centro(p).getByText('10.0.0.2'))
  await visivel(p.getByRole('complementary', { name: 'Contexto' }).getByText('endereço mudou'))
  await botao(p, 'Comparar com a anterior').click()
  const painel = p.getByRole('region', { name: 'Comparação de versões' })
  await visivel(painel.getByText('IP: 10.0.0.2'))
  await capturar(p, 'canal-editado')
  await painel.getByRole('link', { name: 'Abrir comparação' }).click()
  await visivel(p.getByRole('link', { name: 'Voltar à informação' }))
  await capturar(p, 'comparar')
  passo('editar no lugar, painel de comparação e comparação em tela cheia')

  await ligacao(lateral(p), 'Início').click()
  await visivel(p.getByRole('link', { name: 'Comparar r2 de Acesso ao roteador novo' }))
  await capturar(p, 'inicio')
  await p.getByRole('link', { name: 'Comparar r2 de Acesso ao roteador novo' }).click()
  await visivel(p.getByRole('link', { name: 'Voltar à informação' }))
  passo('Início lista as últimas alterações e abre a comparação')

  await p.getByRole('link', { name: 'Voltar à informação' }).click()
  await botao(p, 'Histórico').click()
  await visivel(botao(p, 'Restaurar r1'))
  await p.getByRole('radio', { name: 'comparar de r2' }).check()
  assert.ok(await botao(p, 'Comparar r2 com r2').isDisabled())
  await visivel(p.getByText('Escolha duas versões diferentes.'))
  await p.getByRole('radio', { name: 'comparar de r1' }).check()
  await capturar(p, 'painel-historico')
  await botao(p, 'Restaurar r1').click()
  await botao(p.getByRole('dialog'), 'Restaurar r1').click()
  await visivel(centro(p).getByText('10.0.0.1', { exact: true }))
  await capturar(p, 'painel-ler')
  passo('restaurar')

  const obra = 'Início da obra na sala 3'
  await irAoCanal(p, 'reforma')
  await abrirPagina(p, obra)
  const outra = await sessao()
  await outra.goto(new URL(p.url()).pathname)
  await entrar(outra)
  await visivel(titulo(outra, obra))
  for (const q of [p, outra]) await botao(q, 'Editar').click()
  const editor = (q) => q.getByRole('form', { name: `Editar ${obra}` })
  await campo(editor(p), 'Texto do bloco 1').fill('Texto da primeira sessão.')
  await campo(editor(outra), 'Texto do bloco 1').fill('Texto da segunda sessão.')
  await botao(editor(p), 'Salvar').click()
  await visivel(centro(p).getByText('Texto da primeira sessão.'))
  await botao(editor(outra), 'Salvar').click()
  await visivel(outra.getByRole('region', { name: 'Conflito' }))
  assert.equal(await campo(editor(outra), 'Texto do bloco 1').inputValue(), 'Texto da segunda sessão.')
  const desativado = botao(editor(outra), 'Salvar')
  assert.ok(await desativado.isDisabled())
  const razao = await contraste(desativado)
  assert.ok(razao >= 4.5, `botão desativado com contraste ${razao.toFixed(2)}`)
  const mudadas = await outra.getByRole('region', { name: 'Conflito' }).locator('.linha.entrou, .linha.saiu').allInnerTexts()
  assert.deepEqual(mudadas.map((l) => l.replace(/^[+−]\s*/, '').trim()), ['Texto da primeira sessão.', 'Texto da segunda sessão.'])
  await capturar(outra, 'conflito')
  await botao(outra, 'Continuar sobre a versão atual').click()
  await botao(editor(outra), 'Salvar').click()
  await visivel(centro(outra).getByText('Texto da segunda sessão.'))
  await outra.context().close()
  passo('conflito entre duas sessões sem perder texto')

  await irAoCanal(p, 'reforma')
  await publicar(p, 'Texto hostil', '<img src=x onerror="console.error(\'XSS\')"> [clique](javascript:console.error(1)) <script>console.error(2)</script>')
  const corpo = p.locator('.documento')
  await visivel(corpo.getByText('clique').first())
  assert.equal(await corpo.locator('img, script, a[href^="javascript:" i]').count(), 0)
  await corpo.getByText('clique').last().click()
  passo('HTML e javascript: não executam')

  await imagens(p)

  await irAoCanal(p, 'reforma')
  const restricao = p.getByRole('dialog', { name: 'Quem acessa #reforma' })
  await botao(p, 'Quem acessa').click()
  await restricao.getByRole('radio', { name: 'Só quem eu escolher' }).check()
  await restricao.getByLabel('Dar acesso a').selectOption({ label: 'Equipe lastro-redes' })
  await botao(restricao, 'Salvar').click()
  // A senha foi confirmada há pouco: vem direto a prévia.
  await confirmarPrevia(p)
  await visivel(no(p, 'restrito reforma'))
  await botao(p, 'Quem acessa').click()
  await restricao.getByRole('radio', { name: /Os mesmos do grupo/ }).check()
  await botao(restricao, 'Salvar').click()
  assert.match(await confirmarPrevia(p, false), /Ganham/)
  await botao(restricao, 'Cancelar').click()
  await visivel(no(p, 'restrito reforma'))
  passo('restringir e reabrir canal mostram quem ganha e quem perde')

  await p.keyboard.press('Control+k')
  await busca(p).fill('switch')
  await visivel(p.getByRole('option', { name: /Reinício do switch/ }))
  // Nome que começa pelo termo antes de título que só o contém.
  assert.match(await p.locator('dialog[open]').getByRole('option').first().innerText(), /^switches/)
  await busca(p).fill('mapa de vlans')
  await visivel(p.getByRole('option', { name: /Mapa de VLANs/ }))
  assert.match(await p.locator('dialog[open]').getByRole('option').first().innerText(), /^Mapa de VLANs/)
  await busca(p).fill('switch')
  await visivel(p.getByRole('option', { name: /Reinício do switch/ }))
  await capturar(p, 'troca-rapida')
  await busca(p).press('Enter')
  await visivel(centro(p).getByRole('link', { name: 'Mapa de VLANs' }))
  await visivel(p.getByText('(desativado)').first())
  await capturar(p, 'canal')
  await p.setViewportSize({ width: 390, height: 844 })
  await botao(p, 'Menu').click()
  await p.screenshot({ path: `${CAPTURAS}/menu-390.png` })
  await acessivel(p, 'menu 390')
  await botao(p, 'Fechar navegação').click()
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('Ctrl+K abre o canal; 40 canais em 4 grupos')

  await irAoCanal(p, 'avisos')
  form = await novaPagina(p)
  await campo(form, 'Título').fill('Escrito antes de a sessão vencer')
  await campo(form, 'Texto do bloco 1').fill('não pode sumir')
  await p.context().clearCookies()
  await campo(form, 'Texto do bloco 1').press('Control+Enter')
  await campo(p, 'Usuário').waitFor()
  await entrar(p)
  await campo(p, 'Usuário').waitFor({ state: 'detached' })
  assert.equal(await campo(form, 'Título').inputValue(), 'Escrito antes de a sessão vencer')
  assert.equal(await campo(form, 'Texto do bloco 1').inputValue(), 'não pode sumir')
  await descartar(p, form)
  passo('sessão vencida pede entrada sem perder o texto')

  await p.goto('/canais/999999')
  await visivel(p.getByText('Canal não encontrado.'))
  await p.goto('/documentos/999999')
  await visivel(p.getByRole('alert'))
  await p.goto('/segredos')
  await visivel(p.getByRole('heading', { name: 'Segredos' }))
  await capturar(p, 'segredos')
  await p.goto('/pessoas')
  await visivel(p.getByRole('heading', { name: 'Pessoas' }))
  await capturar(p, 'pessoas')
  await botao(p, 'Sair').click()
  await visivel(p.getByRole('heading', { name: 'Entrar no Lastro' }))
  passo('endereços diretos, segredos, pessoas e sair')
}

/** Avança com Tab até o controle com este nome. */
async function ateComTab(p, nome) {
  for (let i = 0; i < 200; i++) {
    const atual = await p.evaluate(() => {
      const e = document.activeElement
      return e?.getAttribute('aria-label') || e?.labels?.[0]?.textContent || e?.textContent?.trim()
    })
    if (atual === nome) return
    await p.keyboard.press('Tab')
  }
  throw new Error(`Tab não chegou em ${nome}`)
}

/** O caminho de quem nunca viu o sistema, só por teclado: criar um colega e dar acesso a um canal. */
async function gente(p) {
  const tecla = (t) => p.keyboard.press(t)
  const digitar = (t) => p.keyboard.type(t)
  const ate = (nome) => ateComTab(p, nome)
  const dialogo = (name) => p.getByRole('dialog', { name })
  const senhaPorTeclado = async () => {
    const d = dialogo('Confirme sua senha')
    await d.waitFor()
    await digitar(SENHA)
    await tecla('Enter')
    await d.waitFor({ state: 'detached' })
  }

  await p.goto('/')
  await campo(p, 'Usuário').waitFor()
  await digitar(LOGIN)
  await tecla('Tab')
  await digitar(SENHA)
  await tecla('Enter')
  await visivel(titulo(p, 'Início'))
  await ate('Pessoas e acesso')
  await tecla('Enter')
  await visivel(titulo(p, 'Pessoas'))
  await capturar(p, 'pessoas')
  await ate('Criar conta')
  await tecla('Enter')
  await dialogo('Criar conta').waitFor()
  await digitar('Colega Novo')
  await tecla('Tab')
  await digitar('colega')
  await capturar(p, 'criar-conta')
  await tecla('Enter')
  await senhaPorTeclado()
  const inicial = dialogo('Senha inicial').getByText(/^[0-9a-f]{24}$/)
  await inicial.waitFor()
  const recebida = (await inicial.innerText()).trim()
  await capturar(p, 'senha-inicial')
  await tecla('Escape')
  await visivel(p.getByRole('listitem').filter({ hasText: 'Colega Novo' }))

  // O canal é de um grupo restrito: o diálogo do canal leva ao grupo.
  await tecla('Control+k')
  await busca(p).waitFor()
  await digitar('servidores')
  await tecla('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: /servidores$/ }))
  await ate('Quem acessa')
  await tecla('Enter')
  const doCanal = dialogo('Quem acessa #servidores')
  await doCanal.waitFor()
  await capturar(p, 'acesso-do-canal')
  await ate('Quem acessa o grupo Sistemas')
  await tecla('Enter')
  const doGrupo = dialogo('Quem acessa o grupo Sistemas')
  await doGrupo.waitFor()
  await ate('Dar acesso a')
  await digitar('Colega')
  await visivel(doGrupo.getByRole('listitem').filter({ hasText: 'Colega Novo' }))
  await capturar(p, 'acesso-do-grupo')
  await ate('Salvar')
  await tecla('Enter')
  const previa = dialogo('Quem ganha e quem perde')
  // A confirmação de senha ainda vale do passo anterior.
  await previa.waitFor()
  assert.match(await previa.innerText(), /Colega Novo: .*#servidores/)
  await capturar(p, 'previa')
  await tecla('Enter')
  await previa.waitFor({ state: 'detached' })
  await doGrupo.waitFor({ state: 'detached' })
  passo('só teclado: criar um colega e dar acesso a um canal de grupo restrito')

  // Uma página de Humanos aponta para uma da IA, que o colega não vê.
  await irAoCanal(p, 'geral')
  await publicar(p, 'Ponte para a IA', 'Ver [[Resumo gerado sobre os switches]].')
  await visivel(p.getByRole('complementary', { name: 'Contexto' }).getByRole('heading', { name: 'Aponta para' }))
  const ponte = new URL(p.url()).pathname

  // O colega entra, é obrigado a trocar a senha e vê o canal.
  const c = await sessao()
  const respostas = []
  c.on('response', async (r) => {
    if (r.url().includes('/api/')) respostas.push(await r.text().catch(() => ''))
  })
  await c.goto('/')
  await campo(c, 'Usuário').fill('colega')
  await c.getByLabel('Senha', { exact: true }).fill(recebida)
  await botao(c, 'Entrar').click()
  await visivel(c.getByRole('heading', { name: 'Escolha sua senha' }))
  await capturar(c, 'primeira-senha')
  const senhas = c.locator('input[type=password]')
  await senhas.first().fill(recebida)
  for (let i = 1; i < (await senhas.count()); i++) await senhas.nth(i).fill(NOVA_SENHA)
  await botao(c, 'Trocar senha').click()
  await visivel(titulo(c, 'Início'))
  await irAoCanal(c, 'servidores')
  assert.equal(await botao(c, 'Quem acessa').count(), 0, 'quem só escreve não muda o acesso')
  passo('o colega troca a senha recebida e vê o canal')

  assert.equal(await no(c, 'IA').count(), 0, 'ramo IA na árvore de quem não tem acesso')
  assert.equal(await no(c, 'notas').count(), 0)
  await c.goto(ponte)
  await visivel(titulo(c, 'Ponte para a IA'))
  await c.waitForLoadState('networkidle')
  assert.equal(await c.getByRole('heading', { name: 'Aponta para' }).count(), 0, 'referência a página oculta')
  assert.ok(!(await c.content()).includes('ramo-ia'), 'marca da IA no HTML')
  assert.ok(respostas.length && !respostas.some((t) => /"espaco":\s*"ia"|Rascunhos|"notas"/.test(t)), 'IA nas respostas')
  await c.context().close()
  passo('sem acesso à IA: nem ramo, nem marca, nem resposta, nem referência')

  await ligacao(lateral(p), 'Pessoas e acesso').click()
  const abas = p.getByRole('navigation', { name: 'Pessoas e acesso' })
  await abas.getByRole('link', { name: 'Equipes' }).click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'lastro-redes' }))
  await capturar(p, 'equipes')
  await botao(p, 'Criar equipe').click()
  await campo(dialogo('Criar equipe'), 'Nome da equipe').fill('Temporária')
  await botao(dialogo('Criar equipe'), 'Criar equipe').click()
  await dialogo('Criar equipe').waitFor({ state: 'detached' })
  await botao(p, 'Editar a equipe Temporária').click()
  const editar = dialogo('Equipe Temporária')
  await campo(editar, 'Nome').fill('Plantão noturno')
  await editar.getByRole('group', { name: 'Na equipe' }).getByRole('checkbox', { name: /Colega Novo/ }).check()
  await capturar(p, 'editar-equipe')
  await editar.getByRole('group', { name: 'Quem responde pela equipe' }).getByRole('checkbox', { name: /Colega Novo/ }).check()
  await botao(editar, 'Salvar').click()
  await editar.waitFor({ state: 'detached' })
  await botao(p, 'Editar a equipe Plantão noturno').click()
  await botao(dialogo('Equipe Plantão noturno'), 'Apagar equipe').click()
  await botao(dialogo('Equipe Plantão noturno'), 'Sim, apagar').click()
  await dialogo('Equipe Plantão noturno').waitFor({ state: 'detached' })
  assert.equal(await p.getByRole('listitem').filter({ hasText: 'Plantão noturno' }).count(), 0)
  passo('equipes: criar, renomear e apagar')

  await abas.getByRole('link', { name: 'O que podem fazer' }).click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'Administrador' }))
  await capturar(p, 'papeis')

  await ligacao(lateral(p), 'Segredos').click()
  await p.getByRole('button', { name: /^Quem revela/ }).first().click()
  const revela = p.getByRole('dialog').last()
  await revela.waitFor()
  await capturar(p, 'quem-revela')
  await botao(revela, 'Cancelar').click()
  passo('telas de pessoas, equipes, papéis e quem revela sem rolagem lateral nem falha de acessibilidade')
}

/** Aceite 4: achar pela árvore, pela busca e pelo índice, e publicar, só com teclado. */
async function teclado(p) {
  const tecla = (t) => p.keyboard.press(t)
  const digitar = (t) => p.keyboard.type(t)
  const ate = (nome) => ateComTab(p, nome)
  const focado = () => p.evaluate(() => document.activeElement?.textContent?.trim())
  const descer = async (nome) => {
    for (let i = 0; i < 120 && (await focado()) !== nome; i++) await tecla('ArrowDown')
    assert.equal(await focado(), nome)
  }

  await p.goto('/')
  await campo(p, 'Usuário').waitFor()
  await digitar(LOGIN)
  await tecla('Tab')
  await digitar(SENHA)
  await tecla('Enter')
  await visivel(titulo(p, 'Início'))
  await visivel(no(p, 'switches'))

  // Pela árvore.
  for (let i = 0; i < 10 && (await p.evaluate(() => document.activeElement?.getAttribute('role'))) !== 'treeitem'; i++) await tecla('Tab')
  await tecla('Home')
  assert.equal(await focado(), 'Humanos')
  await tecla('ArrowLeft')
  assert.equal(await no(p, 'Humanos').getAttribute('aria-expanded'), 'false')
  await tecla('ArrowRight')
  await tecla('End')
  await tecla('Home')
  await descer('switches')
  await tecla('ArrowRight')
  await visivel(no(p, 'Mapa de VLANs'))
  await descer('Mapa de VLANs')
  await tecla('Enter')
  await visivel(titulo(p, 'Mapa de VLANs'))
  passo('só teclado: achar uma página pela árvore')

  // Pela busca.
  await tecla('Control+k')
  await busca(p).waitFor()
  await digitar('Porta 12')
  await visivel(p.getByRole('option', { name: /Porta 12 com perda de pacotes/ }))
  await busca(p).fill('termoausente')
  assert.equal(await p.getByRole('option', { name: /Porta 12 com perda de pacotes/ }).count(), 0)
  await busca(p).fill('Porta 12')
  await visivel(p.getByRole('option', { name: /Porta 12 com perda de pacotes/ }))
  await tecla('Enter')
  await visivel(titulo(p, 'Porta 12 com perda de pacotes'))
  passo('só teclado: achar uma página pela busca')

  // O trecho aparece no resultado e Enter abre já na seção; de novo, com a página aberta.
  for (const termo of ['console', 'console']) {
    await p.setViewportSize({ width: 1440, height: 900 })
    await tecla('Control+k')
    await busca(p).fill(termo)
    const opcao = p.getByRole('option', { name: /Reinício do switch.*Passos/ })
    await visivel(opcao)
    assert.equal(await opcao.locator('mark').first().innerText(), 'console')
    await capturar(p, 'busca-trecho')
    // Janela baixa: a seção só aparece se a página rolar até ela.
    await p.setViewportSize({ width: 1440, height: 260 })
    await p.evaluate(() => document.querySelector('.leitura').scrollTo(0, 0))
    await tecla('Enter')
    await p.waitForURL(/\/documentos\/\d+#passos$/)
    await p.waitForFunction(() => {
      const h = document.getElementById('passos')?.getBoundingClientRect()
      return h && h.top >= 0 && h.bottom <= innerHeight && document.querySelector('.leitura').scrollTop > 0
    })
  }
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('busca mostra o trecho e abre na seção')

  // Pelo índice do canal.
  await tecla('Control+k')
  await digitar('switches')
  await tecla('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: /switches$/ }))
  await visivel(centro(p).getByRole('link', { name: 'Mapa de VLANs' }))
  await tecla('j')
  const primeira = await focado()
  await tecla('j')
  assert.notEqual(await focado(), primeira)
  await tecla('k')
  assert.equal(await focado(), primeira)
  await tecla('Enter')
  await visivel(titulo(p, primeira))
  passo('só teclado: índice do canal com J, K e Enter')

  // Publicar um registro.
  await tecla('c')
  await formNovo(p).waitFor()
  await tecla('Control+k')
  assert.equal(await busca(p).count(), 0)
  await digitar('Enviado só pelo teclado')
  await tecla('Enter')
  await digitar('Primeira linha.')
  await tecla('Control+Enter')
  await visivel(titulo(p, 'Enviado só pelo teclado'))
  await tecla('e')
  await p.getByRole('form', { name: 'Editar Enviado só pelo teclado' }).waitFor()
  await ate('Texto do bloco 1')
  await tecla('Control+a')
  await digitar('Editado pelo teclado.')
  await tecla('Control+Enter')
  await p.getByRole('form', { name: 'Editar Enviado só pelo teclado' }).waitFor({ state: 'detached' })
  await visivel(centro(p).getByText('Editado pelo teclado.'))
  await tecla('h')
  await visivel(p.getByRole('heading', { name: 'Histórico' }))
  await p.goBack()
  await visivel(centro(p).getByText('Editado pelo teclado.'))
  await tecla('d')
  await p.getByRole('region', { name: 'Comparação de versões' }).waitFor()
  await tecla('Escape')
  await p.getByRole('region', { name: 'Comparação de versões' }).waitFor({ state: 'detached' })
  // Próxima e anterior dentro do canal.
  await p.waitForLoadState('networkidle')
  await tecla('j')
  await titulo(p, 'Enviado só pelo teclado').waitFor({ state: 'detached' })
  await p.locator('.cabecalho h1').waitFor()
  await tecla('k')
  await visivel(titulo(p, 'Enviado só pelo teclado'))
  await tecla('[')
  await lateral(p).waitFor({ state: 'hidden' })
  await tecla('[')
  await lateral(p).waitFor()
  await tecla(']')
  await p.getByRole('complementary', { name: 'Contexto' }).waitFor({ state: 'hidden' })
  await tecla(']')
  await tecla('?')
  await p.getByRole('dialog', { name: 'Atalhos de teclado' }).waitFor()
  await tecla('Escape')

  await tecla('c')
  const form = formNovo(p)
  await form.waitFor()
  await digitar('Blocos pelo teclado')
  await tecla('Enter')
  await digitar('/')
  await visivel(form.getByRole('group', { name: 'Tipo do bloco' }))
  await tecla('Tab')
  await tecla('Enter')
  await digitar('Ramal')
  await tecla('Tab')
  await digitar('201')
  await tecla('Control+Enter')
  await visivel(titulo(p, 'Blocos pelo teclado'))
  await visivel(centro(p).getByText('Ramal'))
  passo('só teclado: publicar, editar, E/H/D/J/K/[/]/?/Esc e blocos')

  const outra = await sessao()
  await outra.goto('/')
  await entrar(outra)
  await visivel(titulo(outra, 'Início'))

  await ate('Trocar senha')
  await tecla('Enter')
  const caixa = p.getByRole('dialog', { name: 'Trocar senha' })
  await caixa.waitFor()
  await visivel(caixa.getByText('Mínimo de 12 caracteres'))
  await ate('Senha atual')
  await digitar(SENHA)
  await tecla('Tab')
  await digitar('curta')
  await tecla('Tab')
  await visivel(caixa.getByText('Use pelo menos 12 caracteres'))
  await digitar('outra coisa')
  await tecla('Tab')
  await visivel(caixa.getByText('As senhas não são iguais'))
  const nova = caixa.getByLabel('Nova senha', { exact: true })
  const repetida = caixa.getByLabel('Repita a nova senha', { exact: true })
  await nova.fill(NOVA_SENHA)
  await repetida.fill(NOVA_SENHA)
  await repetida.press('Tab')
  await caixa.getByText('As senhas não são iguais').waitFor({ state: 'detached' })
  await capturar(p, 'trocar-senha')

  // Senha atual errada: o erro fica ao lado do campo e a sessão continua.
  await caixa.getByLabel('Senha atual', { exact: true }).fill('não é esta')
  await repetida.press('Enter')
  await visivel(caixa.getByText('A senha atual não confere'))
  assert.equal(await nova.inputValue(), NOVA_SENHA)
  await caixa.getByLabel('Senha atual', { exact: true }).fill(SENHA)
  await repetida.press('Enter')
  await visivel(caixa.getByText('Senha trocada'))
  await acessivel(p, 'senha trocada')
  const guardado = await p.evaluate(() => JSON.stringify([location.href, { ...localStorage }, { ...sessionStorage }]))
  assert.ok(!guardado.includes(NOVA_SENHA) && !guardado.includes(SENHA), 'senha em URL ou armazenamento')
  assert.ok(!guardado.includes('pelo teclado'), 'texto digitado no armazenamento do navegador')
  await tecla('Escape')
  await caixa.waitFor({ state: 'detached' })

  await outra.reload()
  await campo(outra, 'Usuário').waitFor()
  await entrar(outra)
  await visivel(outra.getByText('Usuário ou senha não conferem.'))
  await entrar(outra, NOVA_SENHA)
  await visivel(titulo(outra, 'Início'))
  await outra.context().close()
  passo('trocar a senha pelo teclado: erros no campo, outra sessão cai, só a nova entra')
}

/** Servidor atrasado de propósito: segura os pedidos deste método e caminho até `soltar`. */
async function segurar(p, metodo, caminho) {
  let abrir
  const portao = new Promise((r) => (abrir = r))
  const pedidos = []
  const casa = (url) => caminho.test(url.pathname)
  await p.route(casa, async (rota) => {
    if (rota.request().method() !== metodo) return rota.fallback()
    pedidos.push(rota.request())
    await portao
    await rota.continue().catch(() => {}) // o navegador pode ter cancelado
  })
  return {
    pedidos,
    soltar: async () => {
      abrir()
      await p.unroute(casa)
    },
  }
}

/** O botão diz o que está fazendo, avisa que está ocupado e não aceita outro clique. */
async function ocupado(l) {
  await l.waitFor()
  assert.equal(await l.getAttribute('aria-busy'), 'true')
  assert.ok(await l.isDisabled(), 'botão ocupado continua clicável')
}

/** Texto ligado ao campo por `aria-describedby`. */
const descricao = (l) =>
  l.evaluate((e) => (e.getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent ?? '').join(' '))

async function invalido(l, esperado) {
  await l.page().waitForFunction((e) => e.getAttribute('aria-invalid') === 'true', await l.elementHandle())
  assert.match(await descricao(l), esperado)
}

async function espera(p) {
  const aviso = (q, texto) => q.getByRole('status').filter({ hasText: texto }).first()

  await p.goto('/')
  await campo(p, 'Usuário').waitFor()
  await entrar(p)
  await visivel(titulo(p, 'Início'))
  await irAoCanal(p, 'geral')

  // 1. Publicar: um pedido só, e o editor não destrava ao trocar de canal.
  let form = await novaPagina(p)
  await campo(form, 'Título').fill('Página com servidor lento')
  await campo(form, 'Texto do bloco 1').fill('texto')
  let preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await botao(form, 'Publicar').click()
  await ocupado(botao(form, 'Publicando…'))
  assert.ok(await campo(form, 'Título').isDisabled(), 'campo aceita texto durante o envio')
  assert.ok(await campo(form, 'Texto do bloco 1').isDisabled())
  assert.ok(await botao(form, 'Cancelar').isDisabled())
  await p.keyboard.press('Control+Enter')
  await irAoCanal(p, 'avisos')
  await irAoCanal(p, 'geral')
  await novaPagina(p)
  assert.ok(await campo(form, 'Título').isDisabled(), 'editor reaberto destravado durante o envio')
  assert.equal(preso.pedidos.length, 1, 'envio duplicado')
  await preso.soltar()
  await form.waitFor({ state: 'detached' })
  await visivel(centro(p).getByRole('link', { name: 'Página com servidor lento' }))
  passo('publicar: Publicando…, um pedido só, travado mesmo trocando de canal')

  // 2. Demora de 10 s: leitura se cancela; gravação não é abortada nem repetida.
  preso = await segurar(p, 'GET', /\/api\/usuarios$/)
  await ligacao(lateral(p), 'Pessoas e acesso').click()
  await visivel(aviso(p, 'O servidor está demorando a responder'))
  await capturar(p, 'demora-leitura', false)
  await botao(p, 'Cancelar o pedido').click()
  await visivel(p.getByRole('alert').filter({ hasText: 'Cancelado' }))
  await preso.soltar()
  await botao(p, 'Tentar de novo').click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'mferreira' }))

  await irAoCanal(p, 'geral')
  form = await novaPagina(p)
  await campo(form, 'Título').fill('Gravação que demora')
  preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await botao(form, 'Publicar').click()
  await visivel(aviso(p, 'Pode já ter sido salvo'))
  assert.equal(await botao(p, 'Cancelar o pedido').count(), 0, 'gravação não pode ser abortada')
  assert.equal(await ligacao(p, 'Conferir em outra aba').first().getAttribute('target'), '_blank')
  assert.equal(await campo(form, 'Título').inputValue(), 'Gravação que demora')
  await capturar(p, 'demora-gravacao', false)
  await preso.soltar()
  await visivel(titulo(p, 'Gravação que demora'))
  await aviso(p, 'Pode já ter sido salvo').waitFor({ state: 'detached' })
  assert.equal(preso.pedidos.length, 1)

  // Conexão que cai no meio da gravação.
  await irAoCanal(p, 'geral')
  form = await novaPagina(p)
  quedaProvocada = true
  let tentativas = 0
  await p.route(/\/api\/documentos$/, (rota) => (rota.request().method() === 'POST' ? (tentativas++, rota.abort()) : rota.fallback()))
  await campo(form, 'Título').fill('Que falha')
  const bloco = campo(form, 'Texto do bloco 1')
  await bloco.fill('não pode sumir')
  await bloco.press('Control+Enter')
  await visivel(p.getByRole('alert').filter({ hasText: 'pode já ter sido salvo' }))
  await visivel(ligacao(p, 'Conferir em outra aba'))
  await p.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Texto do bloco 1')
  await p.waitForTimeout(1500)
  assert.equal(tentativas, 1, 'tentou de novo sozinho')
  assert.equal(await bloco.inputValue(), 'não pode sumir')
  assert.equal(await campo(form, 'Título').inputValue(), 'Que falha')
  await p.unroute(/\/api\/documentos$/)
  quedaProvocada = false
  await descartar(p, form)
  passo('demora: aviso em 10 s, leitura cancelável, gravação sem abortar nem repetir')

  // 3. Botões ocupados e reação ao toque.
  const nova = await sessao()
  await nova.goto('/')
  preso = await segurar(nova, 'POST', /\/api\/sessao\/local$/)
  await entrar(nova)
  await ocupado(botao(nova, 'Entrando…'))
  await preso.soltar()
  await visivel(titulo(nova, 'Início'))
  await nova.context().close()
  await organizar(p, '+ Novo grupo')
  await campo(p, 'Nome').fill('Plantão')
  preso = await segurar(p, 'POST', /\/api\/categorias$/)
  await botao(p, 'Salvar').click()
  await ocupado(botao(p, 'Salvando…'))
  await campo(p, 'Nome').press('Enter')
  assert.equal(preso.pedidos.length, 1)
  await preso.soltar()
  await p.getByRole('dialog').waitFor({ state: 'detached' })

  const atalhos = botao(lateral(p), 'Atalhos')
  const filtro = () => atalhos.evaluate((e) => [getComputedStyle(e).filter, getComputedStyle(e).transitionDuration])
  await atalhos.hover()
  assert.equal((await filtro())[0], 'none')
  await p.mouse.down()
  const [apertado, transicao] = await filtro()
  await p.mouse.up()
  assert.notEqual(apertado, 'none', 'sem reação ao apertar')
  assert.equal(transicao, '0s')
  await p.keyboard.press('Escape')
  passo('botões: texto e aria-busy enquanto processa, reação imediata ao apertar')

  // 4. Cada campo é conferido ao sair dele.
  let pedidos = 0
  const contar = (r) => r.method() === 'POST' && (pedidos += 1)
  p.on('request', contar)
  await organizar(p, '+ Novo grupo')
  const dialogo = p.getByRole('dialog')
  await campo(dialogo, 'Nome').press('Tab')
  await invalido(campo(dialogo, 'Nome'), /Dê um nome.*Ex\./)
  await botao(dialogo, 'Salvar').click()
  assert.ok(await campo(dialogo, 'Nome').evaluate((e) => e === document.activeElement), 'foco não foi para o campo errado')
  await capturar(p, 'campos-grupo')
  await campo(dialogo, 'Nome').fill('x'.repeat(100))
  await campo(dialogo, 'Nome').press('Tab')
  assert.equal(await campo(dialogo, 'Nome').getAttribute('aria-invalid'), 'false')
  await botao(dialogo, 'Cancelar').click()
  await organizar(p, 'Novo canal em Obras')
  await campo(p, 'Nome').press('Tab')
  await invalido(campo(p, 'Nome'), /Dê um nome/)
  await botao(p.getByRole('dialog'), 'Cancelar').click()

  await ligacao(lateral(p), 'Segredos').click()
  await visivel(p.getByRole('heading', { name: 'Guardar segredo' }))
  for (const [nome, erro] of [['Rótulo', /Ex\.: /], ['Equipe que pode mostrar', /Escolha a equipe/]]) {
    await p.getByLabel(nome, { exact: true }).press('Tab')
    await invalido(p.getByLabel(nome, { exact: true }), erro)
  }
  const valor = p.getByLabel('Valor', { exact: true })
  await valor.focus()
  await valor.press('Tab')
  await invalido(valor, /Digite o valor/)
  await botao(p, 'Guardar no cofre').click()
  assert.equal(pedidos, 0, 'formulário inválido foi enviado')
  p.off('request', contar)
  await capturar(p, 'campos-segredo')
  await p.setViewportSize({ width: 390, height: 844 })
  const linha = p.getByRole('row').nth(1)
  const celulas = linha.getByRole('cell')
  assert.equal(await celulas.count(), 4)
  const caixas = await celulas.evaluateAll((l) => l.map((e) => e.getBoundingClientRect().toJSON()))
  caixas.forEach((c, i) => assert.ok(i === 0 || c.top >= caixas[i - 1].bottom - 1, 'colunas lado a lado em 390'))
  assert.ok(caixas.every((c) => c.width > 300), 'célula estreita: palavra quebra no meio')
  const topos = await celulas.last().getByRole('button').evaluateAll((l) => l.map((e) => e.getBoundingClientRect().top))
  assert.equal(new Set(topos).size, 1, 'botões não estão lado a lado')
  assert.ok(await p.locator('.rolagem').evaluate((e) => e.scrollWidth <= e.clientWidth), 'rolagem lateral em Segredos')
  assert.equal(await p.getByRole('columnheader').count(), 4, 'leitor de tela perdeu os cabeçalhos')
  await p.setViewportSize({ width: 1440, height: 900 })
  await campo(p, 'Rótulo').fill('Impressora do térreo')
  await p.getByRole('combobox', { name: 'Equipe que pode mostrar' }).selectOption({ label: 'lastro-redes' })
  await valor.fill('Valor-Que-Nao-Repete-93')
  await valor.press('Tab')
  assert.equal(await valor.getAttribute('aria-invalid'), 'false')
  assert.ok(!(await p.locator('body').innerText()).includes('Nao-Repete'), 'valor repetido na tela')
  preso = await segurar(p, 'POST', /\/api\/segredos$/)
  await botao(p, 'Guardar no cofre').click()
  await ocupado(botao(p, 'Guardando…'))
  await preso.soltar()
  await visivel(p.getByText('Guardado.'))
  assert.equal(await campo(p, 'Rótulo').getAttribute('aria-invalid'), 'false')
  await botao(p, 'Trocar Impressora do térreo').click()
  const troca = p.getByRole('dialog')
  await troca.getByLabel('Novo valor').press('Tab')
  await invalido(troca.getByLabel('Novo valor'), /Digite o valor/)
  await botao(troca, 'Cancelar').click()
  passo('campos: conferidos ao sair, erro ligado ao campo, sem repetir a senha')

  // 5. Editar e Histórico à vista; o resto em Mais.
  const alvo = 'Gravação que demora'
  await irAoCanal(p, 'geral')
  await abrirPagina(p, alvo)
  const mais = botao(p, `Mais ações de ${alvo}`)
  const copiar = botao(p, `Copiar link de ${alvo}`)
  assert.equal(await mais.getAttribute('aria-expanded'), 'false')
  assert.equal(await copiar.count(), 0)
  await mais.focus()
  await p.keyboard.press('Enter')
  assert.equal(await mais.getAttribute('aria-expanded'), 'true')
  await visivel(botao(p, `Mover ${alvo}`))
  await visivel(botao(p, `Arquivar ${alvo}`))
  await capturar(p, 'mais')
  await mais.focus()
  await p.keyboard.press('Tab')
  assert.ok(await copiar.evaluate((e) => e === document.activeElement))
  await p.keyboard.press('Escape')
  await copiar.waitFor({ state: 'detached' })
  assert.ok(await mais.evaluate((e) => e === document.activeElement), 'Esc não devolveu o foco')
  await mais.click()
  await titulo(p, alvo).click()
  await copiar.waitFor({ state: 'detached' })
  const endereco = new URL(p.url()).pathname
  passo('Mais: teclado, Esc devolve o foco, clique fora fecha')

  const toque = await sessao({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })
  await toque.goto(endereco)
  await entrar(toque)
  await botao(toque, 'Comparar com a anterior').tap()
  await toque.waitForURL(/\/diff\?/)
  await visivel(ligacao(toque, 'Voltar à informação'))
  await toque.goto(endereco)
  await botao(toque, 'Menu').tap()
  assert.equal(await ligacao(lateral(toque), 'Registros').isVisible(), false)
  await botao(lateral(toque), 'Sistema').tap()
  await visivel(ligacao(lateral(toque), 'Registros'))
  await botao(toque, 'Fechar navegação').tap()
  passo('no toque: comparar abre tela própria e Sistema recolhe')
  const maisToque = botao(toque, `Mais ações de ${alvo}`)
  await maisToque.tap()
  assert.ok((await botao(toque, `Mover ${alvo}`).boundingBox()).height >= 44)
  await acessivel(toque, 'mais no toque')
  await toque.screenshot({ path: `${CAPTURAS}/mais-toque-390.png` })
  await botao(toque, `Mover ${alvo}`).tap()
  await botao(toque.getByRole('dialog'), 'Cancelar').tap()
  await toque.getByRole('dialog').waitFor({ state: 'detached' })
  assert.ok(await maisToque.evaluate((e) => e === document.activeElement), 'diálogo não devolveu o foco para Mais')
  await maisToque.tap()
  preso = await segurar(toque, 'PUT', /\/arquivado$/)
  await botao(toque, `Arquivar ${alvo}`).tap()
  await ocupado(botao(toque, `Arquivando ${alvo}`))
  await preso.soltar()
  await visivel(toque.getByText(`“${alvo}” arquivada.`))
  await botao(toque, 'Desfazer').tap()
  await toque.getByText(`“${alvo}” arquivada.`).waitFor({ state: 'detached' })
  await toque.context().close()
  passo('Mais no toque: alvos de 44 px, Mover, Arquivar e Desfazer')
}

/** Dois espaços. Só há conta local aqui: quem não administra é simulado aqui e conferido de verdade em `gente`. */
async function espacos(p) {
  await p.goto('/')
  await entrar(p)
  await visivel(titulo(p, 'Início'))
  // Os dois ramos se distinguem por nome e símbolo, não só por cor.
  for (const nome of ['Humanos', 'IA']) {
    await visivel(no(p, nome))
    assert.equal(await no(p, nome).locator('svg.icone').count(), 2)
  }
  await capturar(p, 'ia-vazio')

  await organizar(p, '+ Novo grupo na IA')
  const dialogo = p.getByRole('dialog')
  assert.equal(await dialogo.getByRole('button', { name: /Quem acessa/ }).count(), 0)
  await campo(dialogo, 'Nome').fill('Rascunhos')
  await botao(dialogo, 'Salvar').click()
  await dialogo.waitFor({ state: 'detached' })
  await organizar(p, 'Novo canal em Rascunhos')
  assert.equal(await dialogo.getByRole('button', { name: /Quem acessa/ }).count(), 0)
  assert.deepEqual(await dialogo.getByRole('combobox', { name: 'Grupo' }).locator('option').allInnerTexts(), ['Rascunhos'])
  await campo(dialogo, 'Nome').fill('notas')
  await botao(dialogo, 'Salvar').click()
  await irAoCanal(p, 'notas')
  await visivel(p.getByText('só quem cuida do espaço IA'))
  const nota = 'Resumo gerado sobre os switches'
  await publicar(p, nota, 'Porta 12 com erro.')
  await visivel(centro(p).getByText('IA · não revisado'))
  await capturar(p, 'ia-pagina')
  await irAoCanal(p, 'notas')
  await visivel(centro(p).getByRole('cell', { name: 'Não revisado' }))
  await capturar(p, 'ia-canal')

  await p.keyboard.press('Control+k')
  await busca(p).fill('switches')
  await visivel(p.getByRole('option', { name: /Resumo gerado.*IA/ }))
  await p.keyboard.press('Escape')
  await ligacao(lateral(p), 'Início').click()
  await visivel(p.getByRole('link', { name: 'notas (IA)' }))
  await visivel(p.getByRole('region', { name: 'IA: não revisadas' }).getByRole('link', { name: nota }))
  passo('espaço IA: sem "quem vê", marca, busca e Início dizem que é da IA')

  // Os botões da lateral: subgrupo escolhido em "Onde fica" e canal com o grupo escolhido.
  await botao(lateral(p), 'Novo grupo').click()
  await dialogo.getByRole('combobox', { name: 'Onde fica' }).selectOption({ label: 'IA · Rascunhos' })
  await capturar(p, 'novo-grupo-lateral')
  await campo(dialogo, 'Nome').fill('Antigos')
  await botao(dialogo, 'Salvar').click()
  await dialogo.waitFor({ state: 'detached' })
  await visivel(no(p, 'Antigos'))
  await botao(lateral(p), 'Novo canal').click()
  await dialogo.getByRole('combobox', { name: 'Grupo' }).selectOption({ label: 'IA · Rascunhos › Antigos' })
  await campo(dialogo, 'Nome').fill('sobras')
  await botao(dialogo, 'Salvar').click()
  await irAoCanal(p, 'sobras')
  await visivel(centro(p).getByText('Rascunhos › Antigos'))
  await publicar(p, 'Página longa', Array.from({ length: 80 }, (_, i) => `Linha ${i}\n\n\`\`\`\ncomando ${i}\n\`\`\``).join('\n\n'))
  await capturar(p, 'ia-subgrupo-pagina-longa')
  await organizar(p, 'Apagar o grupo Antigos')
  await visivel(dialogo.getByText('Páginas, contando as arquivadas: 1'))
  await capturar(p, 'apagar-grupo')
  await botao(dialogo, 'Apagar grupo').click()
  await confirmarSenha(p)
  await no(p, 'Antigos').waitFor({ state: 'detached' })
  await visivel(no(p, 'Rascunhos'))
  passo('subgrupo: criar, usar e apagar; página longa não estica a tela')

  // Mover nos dois sentidos pede confirmação.
  await irAoCanal(p, 'notas')
  await abrirPagina(p, nota)
  await p.waitForFunction(() => {
    const [i, c] = ['.arvore [aria-current]', '.nav-corpo'].map((s) => document.querySelector(s)?.getBoundingClientRect())
    return i && i.top >= c.top && i.bottom <= c.bottom
  })
  // Por endereço direto o canal vem fechado: a marca fica nele, à vista.
  await p.evaluate(() => localStorage.removeItem('lastro.arvore'))
  await p.reload()
  await visivel(titulo(p, nota))
  await p.waitForFunction(() => {
    const [i, c] = ['.arvore [aria-current="location"]', '.nav-corpo'].map((s) => document.querySelector(s)?.getBoundingClientRect())
    return i && i.top >= c.top && i.bottom <= c.bottom
  })
  assert.equal(await p.locator('.arvore [aria-current="page"]').count(), 0, 'o canal devia estar fechado')
  passo('a página aberta fica inteira à vista na árvore; com o canal fechado, o canal')
  await botao(p, 'Revisar e mover para Humanos').click()
  const revisar = p.getByRole('dialog', { name: 'Revisar e mover para Humanos' })
  assert.equal(await revisar.locator('optgroup[label^="IA"]').count(), 0)
  await revisar.getByRole('combobox', { name: 'Canal de destino' }).selectOption({ label: 'avisos' })
  await botao(revisar, 'Mover').click()
  assert.match(await confirmarPrevia(p, false), /quem revisou/)
  await botao(revisar, 'Cancelar').click()
  passo('revisar página da IA a partir do aviso')
  const mover = async (destino, aceitar) => {
    await botao(p, `Mais ações de ${nota}`).click()
    await botao(p, `Mover ${nota}`).click()
    await p.getByRole('combobox', { name: 'Canal de destino' }).selectOption({ label: destino })
    await botao(p.getByRole('dialog', { name: 'Mover informação' }), 'Mover').click()
    return confirmarPrevia(p, aceitar)
  }
  const paraHumano = await mover('avisos', false)
  assert.match(paraHumano, /Ganham/)
  assert.match(paraHumano, /revisões antigas/)
  assert.match(paraHumano, /quem revisou/)
  await botao(p.getByRole('dialog', { name: 'Mover informação' }), 'Cancelar').click()
  await mover('avisos', true)
  await visivel(centro(p).getByText('Humanos').last())
  await centro(p).getByText('IA · não revisado').waitFor({ state: 'detached' })
  assert.match(await mover('notas', true), /Perdem/)
  await visivel(centro(p).getByText('IA · não revisado'))
  passo('mover entre os espaços pede confirmação nos dois sentidos')

  await ligacao(lateral(p), 'Pessoas e acesso').click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'mferreira' }))
  assert.equal(await centro(p).getByRole('listitem').filter({ hasText: LOGIN }).count(), 0, 'emergência em Pessoas')

  await ligacao(lateral(p), 'Registros').click()
  await visivel(titulo(p, 'Registros'))
  await visivel(p.getByText('revelou a senha').first())
  await botao(p, 'Conferir').click()
  await visivel(p.getByText(/íntegra, conferida/))
  const sistema = p.getByRole('region', { name: 'Sistema' })
  await visivel(sistema.getByText('não sei (nenhuma registrada)'))
  await capturar(p, 'registros')
  await p.getByLabel('Tipo').selectOption('senhas')
  await p.waitForURL(/tipo=senhas/)
  await p.getByText('criou o canal').first().waitFor({ state: 'detached' })
  const [baixado] = await Promise.all([p.waitForEvent('download'), botao(p, 'Baixar CSV').press('Enter')])
  const csv = readFileSync(await baixado.path(), 'utf8')
  assert.ok(csv.includes('revelou a senha') && !csv.includes(SEGREDO), 'CSV')
  await p.getByLabel('Tipo').selectOption('')
  await p.getByLabel('Até').fill('2000-01-01')
  await visivel(p.getByText('Nada registrado com esses filtros.'))
  await p.setViewportSize({ width: 390, height: 844 })
  await acessivel(p, 'registros vazio 390')
  await p.getByLabel('Até').fill('')
  await visivel(p.getByText('baixou os registros em CSV').first())
  await acessivel(p, 'registros 390')
  assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= 390), 'rolagem horizontal')
  await p.screenshot({ path: `${CAPTURAS}/registros-390.png` })
  passo('registros: estado, filtro, CSV sem senha, vazio, teclado e 390')

  await botao(p, 'Menu').click()
  await visivel(no(p, 'IA'))
  assert.ok((await no(p, 'IA').boundingBox()).height >= 44)
  await p.screenshot({ path: `${CAPTURAS}/ia-menu-390.png` })
  await acessivel(p, 'menu IA 390')
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('navegação em 390 com os dois ramos')

  const comum = await sessao()
  await comum.route(/\/api\/sessao(\/local)?$/, async (rota) => {
    const r = await rota.fetch()
    if (!r.ok()) return rota.fulfill({ response: r })
    await rota.fulfill({ response: r, json: { ...(await r.json()), admin: false, poderes: [] } })
  })
  await comum.goto('/')
  await entrar(comum)
  await visivel(titulo(comum, 'Início'))
  assert.equal(await no(comum, 'IA').count(), 0)
  await comum.goto('/ia')
  await visivel(comum.getByRole('heading', { name: 'Não encontrado' }))
  assert.equal(await ligacao(lateral(comum), 'Registros').count(), 0)
  await comum.context().close()
  passo('sem o poder, não há ramo IA nem Registros')
}

/** Instalação nova por testes/identidade.sh: primeiro acesso em http://localhost. */
async function novo(p) {
  await p.goto('/')
  await visivel(p.getByRole('heading', { name: 'Criar sua conta' }))
  await capturar(p, 'primeiro-acesso')
  await campo(p, 'Nome').fill('Dona da Casa')
  await campo(p, 'Usuário').fill(LOGIN)
  await p.getByLabel('Senha', { exact: true }).fill(SENHA)
  await botao(p, 'Criar conta e entrar').click()
  await visivel(titulo(p, 'Início'))
  await irAoCanal(p, 'geral')
  await publicar(p, 'A primeira página', 'Escrita sem certificado')
  // Ainda não há envio de imagem na tela: sobe pela API e confere que a leitura a mostra.
  const { csrf } = await (await p.request.get('/api/sessao')).json()
  const envio = await p.request.post('/api/anexos', { headers: { 'x-csrf': csrf, origin: BASE }, data: await p.screenshot() })
  assert.equal(envio.status(), 201)
  await irAoCanal(p, 'geral')
  await publicar(p, 'Página com imagem', `![Planta da casa](anexo:${(await envio.json()).id})`)
  const imagem = centro(p).getByRole('img', { name: 'Planta da casa' })
  await visivel(imagem)
  await imagem.evaluate((e) => e.decode()) // falha se a imagem não carregou
  await capturar(p, 'pagina-com-imagem')
  const [cookie] = await p.context().cookies()
  assert.deepEqual([cookie.name, cookie.secure, cookie.httpOnly, cookie.sameSite], ['sessao', false, true, 'Strict'])
  assert.equal(await p.getByText('sem login').count(), 0)
  // Sem AD, nenhuma tela fala dele.
  for (const rota of ['/', '/pessoas', '/registros']) {
    await p.goto(rota)
    await p.locator('h1').first().waitFor()
    await p.waitForLoadState('networkidle')
    assert.doesNotMatch(await p.locator('body').innerText(), /\bAD\b|LDAP|[Dd]om[ií]nio|[Gg]rupos? d[ea] rede/, rota)
  }
  passo('do zero em http://localhost: criar a conta, escrever a primeira página e ver uma imagem')
}

/** `AUTH_MODE=none`: entra sem senha, e mostrar segredo continua pedindo. */
async function aberto(p) {
  await p.goto('/')
  await visivel(titulo(p, 'Início'))
  await visivel(p.getByText('Aberto neste computador, sem login.'))
  await capturar(p, 'sem-login')
  await lateral(p).getByRole('link', { name: 'Segredos' }).click()
  await campo(p, 'Rótulo').fill('Roteador de casa')
  await p.getByRole('combobox', { name: 'Equipe que pode mostrar' }).selectOption('nova')
  await campo(p, 'Nome da equipe nova').fill('Casa')
  await p.getByLabel('Valor', { exact: true }).fill(SEGREDO)
  await botao(p, 'Guardar no cofre').click()
  const linha = p.getByRole('row').filter({ hasText: 'Roteador de casa' })
  const confirmar = p.getByRole('dialog', { name: 'Confirme sua senha' })
  await confirmar.or(linha).first().waitFor()
  if (await confirmar.count()) await confirmarSenha(p)
  await linha.waitFor()
  // Sessão nova, ainda sem confirmação: a senha da conta é pedida antes de mostrar.
  const outra = await sessao()
  await outra.goto('/segredos')
  await botao(outra, 'Mostrar Roteador de casa').click()
  await visivel(outra.getByRole('dialog', { name: 'Confirme sua senha' }))
  assert.equal(await outra.getByText(SEGREDO).count(), 0)
  await confirmarSenha(outra)
  await visivel(outra.getByText(SEGREDO))
  await outra.context().close()
  passo('sem login: entra direto, com a faixa; mostrar senha pede a senha da conta')
}

/** Configurações: token de IA pela tela, ligar a leitura, usar o token, sessões. */
async function config(p) {
  const aba = (nome) => ligacao(p.getByRole('navigation', { name: 'Configurações' }), nome)
  await p.goto('/configuracoes')
  await entrar(p)
  await visivel(titulo(p, 'Configurações'))
  const ler = p.getByRole('checkbox', { name: 'Permitir que a IA leia o espaço Humanos' })
  const confirmar = p.getByRole('dialog', { name: 'Confirme sua senha' })
  await ler.click()
  await confirmarSenha(p)
  await visivel(p.getByText(/visíveis? para a IA/))
  await aba('Tokens').click()
  await botao(p, 'Criar token').click()
  const novo = p.getByRole('dialog', { name: 'Criar token' })
  await novo.getByRole('radio', { name: 'Uma IA' }).check()
  await campo(novo, 'Nome').fill('ajudante')
  await capturar(p, 'criar-token')
  await botao(novo, 'Criar').click()
  const copia = p.getByRole('dialog', { name: 'Copie o token agora' })
  await confirmar.or(copia).first().waitFor()
  if (await confirmar.count()) await confirmarSenha(p)
  const token = await copia.getByText(/^lastro_[0-9a-f]{64}$/).innerText()
  const cabecalho = { headers: { authorization: `Bearer ${token}` } }
  assert.equal((await p.request.get('/api/documentos', cabecalho)).status(), 200)
  assert.equal((await p.request.get('/api/usuarios', cabecalho)).status(), 403)
  await botao(copia, 'Fechar').click()
  const mandar = async (rota, data) => {
    const r = await p.request.post(`/api${rota}`, { ...cabecalho, data })
    assert.equal(r.status(), 201, `${rota}: ${await r.text()}`)
    return r.json()
  }
  const grupo = await mandar('/categorias', { nome: 'Memória', espaco: 'ia', grupo_leitura: null })
  const canal = (await mandar('/canais', { nome: 'decisões', categoria_id: grupo.id, grupo_leitura: null })).id
  const nota = { canal, descricao: 'Porta do servidor', tipo: 'fato' }
  const fonte = await mandar('/memoria/guardar', { ...nota, titulo: 'Medição da porta', texto: '## Resultado\n\nA porta é 443.' })
  await mandar('/memoria/guardar', { ...nota, titulo: 'Medição da porta', texto: '## Resultado\n\nA porta é 8443.', substitui: { id: fonte.id, base: 1 } })
  const guardada = await mandar('/memoria/guardar', { ...nota, titulo: 'Usar conexão cifrada', texto: 'Vale a porta medida.', fontes: [{ id: fonte.id, revisao: 1 }] })
  await visivel(p.getByRole('listitem', { name: 'ajudante' }))
  await capturar(p, 'tokens')
  await aba('IA').click()
  await visivel(p.getByRole('listitem', { name: 'ajudante' }))
  await capturar(p, 'configuracoes-ia')
  await aba('Sessões').click()
  await visivel(p.getByText(/esta sessão/))
  await capturar(p, 'sessoes')
  passo('configurações: chave da IA, token mostrado uma vez e aceito no cabeçalho, sessões')

  await p.goto(`/documentos/${guardada.id}`)
  const contexto = p.getByRole('complementary', { name: 'Contexto' })
  await visivel(contexto.getByRole('heading', { name: 'Fontes' }))
  await visivel(contexto.getByText('r1 · mudou desde então'))
  await capturar(p, 'fontes')
  await ligacao(contexto, 'Medição da porta').click()
  await visivel(p.getByText('Citada na r1; esta é a r2.'))
  await capturar(p, 'citada')
  await ligacao(centro(p), 'Ver o que mudou').click()
  await p.waitForURL(/diff\?de=1&ate=2$/)
  await p.goto(`/documentos/${fonte.id}?v=2#resultado`)
  await visivel(titulo(p, 'Medição da porta'))
  assert.equal(await p.getByText(/^Citada na/).count(), 0)
  passo('nota guardada pela IA mostra as fontes; citação antiga avisa e leva à comparação')
}

/** O `telas.sh` sobe sem o conversor: o resto do fluxo usa respostas simuladas. */
async function livros(p) {
  await p.goto('/')
  // Vem depois de `teclado`, que troca a senha.
  await entrar(p, NOVA_SENHA)
  await visivel(titulo(p, 'Início'))
  const importar = botao(lateral(p), 'Importar livro')
  const dialogo = p.getByRole('dialog', { name: 'Importar livro' })
  const arquivo = { name: 'redes.md', mimeType: 'text/markdown', buffer: Buffer.from('# Um\n\ntexto\n') }
  /** Só pelo teclado: Enter no botão, Enter no campo de arquivo. */
  // Um ouvinte só, desde o começo: ligado a cada vez, o Enter às vezes chegava antes dele.
  p.on('filechooser', (seletor) => void seletor.setFiles(arquivo))
  const escolher = async () => {
    await dialogo.getByLabel(/Arquivo do livro/).focus()
    await p.keyboard.press('Enter')
  }
  await importar.focus()
  await p.keyboard.press('Enter')
  await escolher()
  await visivel(dialogo.getByText('docker compose --profile livros up -d', { exact: false }))
  await capturar(p, 'livro-desligado')
  await p.keyboard.press('Escape')
  await dialogo.waitFor({ state: 'detached' })
  assert.equal(await importar.evaluate((e) => e === document.activeElement), true, 'o foco não voltou ao botão')

  const id = 'a'.repeat(32)
  const canal = (await (await p.request.get('/api/canais')).json()).categorias.flatMap((g) => g.canais).find((c) => c.nome === 'notas')
  const capitulos = Array.from({ length: 300 }, (_, origem) => ({
    origem, titulo: `Capítulo ${origem + 1}`, descricao: 'Portas e cabos', bytes: 4096,
    comeco: 'O começo do capítulo, com um endereço-comprido-sem-espaços-'.repeat(4),
    secoes: origem === 1 ? [{ secao: 1, titulo: 'Portas' }, { secao: 2, titulo: 'Cabos' }] : [],
    avisos: origem ? [] : ['imagens ficaram de fora'],
    retiradas: origem === 2 ? [{ linha: 7, motivo: 'linha com cara de senha' }] : [],
  }))
  const importacao = (estado, extra) => ({
    id, arquivo: 'redes.md', sha256: '0'.repeat(64), estado, erro: null, criado_em: '2026-12-31T12:00:00Z', mesmo_arquivo: [],
    previa: estado === 'pronta' ? { titulo: 'Redes', autor: 'Autora Inventada', avisos: ['capítulos deduzidos pelo tamanho da letra'], capitulos } : null,
    ...extra,
  })
  let atual = null
  let envio
  let consultas = 0
  const pedidos = []
  const respostas = []
  const apagadas = []
  /** Quando há promessa aqui, o pedido espera por ela. */
  let reterEnvio
  let reterAplicar
  await p.route('**/api/importacoes**', async (rota) => {
    const pedido = rota.request()
    const metodo = pedido.method()
    const responder = (status, corpo) => rota.fulfill({ status, json: corpo })
    if (pedido.url().endsWith('/aplicar')) {
      pedidos.push(pedido.postDataJSON())
      await reterAplicar
      return responder(...respostas.shift())
    }
    if (metodo === 'POST' && reterEnvio) {
      await reterEnvio
      return rota.abort().catch(() => {})
    }
    if (metodo === 'POST') return responder(...envio)
    if (metodo === 'DELETE') {
      apagadas.push(pedido.url().split('/').at(-1))
      atual = null
      return rota.fulfill({ status: 204 })
    }
    consultas++
    return atual ? responder(200, atual) : responder(404, { erro: 'não encontrado' })
  })

  const abrir = async () => {
    await importar.click()
    await dialogo.waitFor()
  }
  await abrir()
  for (const [resposta, texto] of [
    [[503, { erro: 'a fila de conversão está cheia; tente em alguns minutos' }], 'A fila de conversão está cheia'],
    [[429, { erro: 'limite' }], '20 arquivos na última hora'],
    [[422, { erro: 'o arquivo passa do limite de tamanho (LIVRO_MAX_MB)' }], 'LIVRO_MAX_MB'],
  ]) {
    envio = resposta
    await escolher()
    await visivel(dialogo.getByText(texto))
  }

  // Arrastar, converter, cancelar.
  atual = importacao('convertendo')
  envio = [202, { id }]
  const solto = await p.evaluateHandle(() => {
    const d = new DataTransfer()
    d.items.add(new File(['# Um'], 'redes.md'))
    return d
  })
  await dialogo.locator('.soltar').dispatchEvent('drop', { dataTransfer: solto })
  await visivel(dialogo.getByRole('status').getByText('Convertendo redes.md', { exact: false }))
  await capturar(p, 'livro-convertendo', false)
  await botao(dialogo, 'Cancelar').click()
  await visivel(dialogo.getByLabel(/Arquivo do livro/))

  atual = importacao('falhou', { erro: 'o PDF não tem texto' })
  envio = [409, { erro: 'já há uma importação sua: importe ou cancele antes', id }]
  await escolher()
  await visivel(dialogo.getByText('o PDF não tem texto'))

  // Fechar e voltar reencontra; aba escondida não consulta.
  atual = importacao('convertendo')
  await p.keyboard.press('Escape')
  await abrir()
  await visivel(dialogo.getByRole('status').getByText('Convertendo', { exact: false }))
  const esconder = (v) => p.evaluate((v) => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => v })
    document.dispatchEvent(new Event('visibilitychange'))
  }, v)
  await esconder(true)
  await p.waitForTimeout(500)
  const antes = consultas
  await p.waitForTimeout(4500)
  assert.equal(consultas, antes, 'consultou com a aba escondida')
  atual = importacao('pronta')
  await esconder(false)
  await visivel(dialogo.getByText('Prévia pronta: 300 capítulos', { exact: false }))
  await visivel(dialogo.getByText('Capítulo 3, linha 7: linha com cara de senha'))
  const depois = consultas
  await p.waitForTimeout(3000)
  assert.equal(consultas, depois, 'consultou com a prévia pronta')
  await capturar(p, 'livro-previa')
  await p.emulateMedia({ colorScheme: 'dark' })
  await capturar(p, 'livro-previa-escuro')
  await p.emulateMedia({ colorScheme: 'light' })

  const cap = (n) => dialogo.getByRole('textbox', { name: `Título do capítulo ${n}: Capítulo ${n}`, exact: true })
  const marca = (n) => dialogo.getByRole('checkbox', { name: `Importar o capítulo ${n}: Capítulo ${n}`, exact: true })
  await campo(dialogo, 'Nome do canal').press('Enter')
  assert.equal(pedidos.length, 0, 'Enter num campo importou')
  await botao(dialogo, 'Importar').click()
  await visivel(dialogo.getByText('Diga o grupo.', { exact: false }))
  await dialogo.getByRole('combobox', { name: 'Grupo na IA' }).fill('Rascunhos')
  await campo(dialogo, 'Nome do canal').fill('notas')
  await visivel(dialogo.getByText('Já existe um canal com esse nome nesse grupo.', { exact: false }))
  await cap(1).fill('Abertura')
  await marca(3).focus()
  await p.keyboard.press(' ')
  await dialogo.getByRole('checkbox', { name: 'Juntar com o anterior o capítulo 4: Capítulo 4' }).check()
  await dialogo.locator('.capitulo').nth(1).getByText('Descrição e divisão').click()
  await campo(dialogo, 'Descrição do capítulo 2: Capítulo 2').fill('Só as portas')
  await dialogo.getByRole('checkbox', { name: 'Dividir em “Cabos”' }).check()
  await campo(dialogo, 'Nome da página que começa em Cabos').fill('Cabeamento')
  await visivel(dialogo.getByText('Capítulos: 299 de 300 marcados'))

  // As edições sobrevivem ao fechar.
  await botao(dialogo, 'Fechar').click()
  await abrir()
  assert.equal(await cap(1).inputValue(), 'Abertura')

  const importarAgora = () => botao(dialogo, 'Importar').click()
  const falha = dialogo.getByRole('alert')
  for (const [resposta, textos] of [
    [[409, { erro: 'já existe um canal com esse nome: escolha outro ou atualize o livro', pode_atualizar: false }], ['escolha outro ou atualize']],
    [[409, { erro: 'o livro mudou no Lastro', conflitos: [{ pagina: 'Abertura · notas', motivo: 'editada no Lastro' }] }], ['Abertura · notas: editada no Lastro']],
    [[422, { erro: 'há páginas barradas; nada foi gravado', barradas: [{ pagina: null, linha: 2, motivo: 'senha cadastrada' }] }], ['Nos nomes, nas descrições ou no texto, linha 2: senha cadastrada']],
    [[422, { erro: 'parece senha', campo: 'canal' }], ['O nome do canal parece conter']],
    [[422, { erro: 'o grupo está arquivado' }], ['O grupo está arquivado.']],
    [[409, { erro: 'já existe um canal com esse nome: escolha outro ou atualize o livro', pode_atualizar: true }], ['escolha outro ou atualize']],
  ]) {
    respostas.push(resposta)
    await importarAgora()
    for (const texto of textos) await visivel(falha.getByText(texto, { exact: false }))
    assert.equal(await cap(1).inputValue(), 'Abertura', 'o erro perdeu a edição')
  }
  await capturar(p, 'livro-erro')
  // A licença para atualizar é do destino recusado, e só dele.
  const atualizarLivro = botao(dialogo, 'Atualizar este livro')
  const grupoNaIa = dialogo.getByRole('combobox', { name: 'Grupo na IA' })
  assert.equal(await atualizarLivro.count(), 1)
  await campo(dialogo, 'Nome do canal').fill('outro')
  assert.equal(await atualizarLivro.count(), 0, 'atualizar sobrou para outro canal')
  await campo(dialogo, 'Nome do canal').fill('notas')
  await grupoNaIa.fill('Outro grupo')
  assert.equal(await atualizarLivro.count(), 0, 'atualizar sobrou para outro grupo')
  await grupoNaIa.fill('Rascunhos')
  respostas.push([200, { canal_id: canal.id, grupo_id: 1, novas: 299, atualizadas: 0, iguais: 0 }])
  atual = null
  await botao(dialogo, 'Atualizar este livro').click()
  await dialogo.waitFor({ state: 'detached' })
  await p.waitForURL(new RegExp(`/canais/${canal.id}$`))
  await visivel(p.getByRole('heading', { level: 1, name: /notas$/ }))
  const enviado = pedidos.at(-1)
  assert.deepEqual([enviado.grupo, enviado.canal, enviado.atualizar], ['Rascunhos', 'notas', true])
  assert.equal(enviado.capitulos.length, 299)
  assert.deepEqual(enviado.capitulos.slice(0, 3), [
    { origem: 0, titulo: 'Abertura' },
    { origem: 1, descricao: 'Só as portas', dividir: [{ secao: 2, titulo: 'Cabeamento' }] },
    { origem: 3, juntar: true },
  ])
  assert.ok(!JSON.stringify(enviado).includes('começo do capítulo'), 'o texto foi no pedido')
  // Fechar no meio da gravação e reabrir: um pedido só, e quem reabriu não é levado embora.
  atual = importacao('pronta', { id: 'b'.repeat(32) })
  let soltar
  reterAplicar = new Promise((r) => (soltar = r))
  respostas.push([200, { canal_id: canal.id, grupo_id: 1, novas: 300, atualizadas: 0, iguais: 0 }])
  await p.goto('/')
  await visivel(titulo(p, 'Início'))
  await abrir()
  await grupoNaIa.fill('Rascunhos')
  const gravacoes = pedidos.length
  const estado = dialogo.getByRole('status').getByRole('heading', { name: 'Importando…' })
  await importarAgora()
  await visivel(estado)
  assert.equal(await estado.evaluate((e) => e === document.activeElement), true, 'o foco se perdeu ao gravar')
  await botao(dialogo, 'Fechar').click()
  await abrir()
  await visivel(estado)
  assert.equal(await botao(dialogo, 'Importando…').isDisabled(), true)
  await botao(dialogo, 'Importando…').click({ force: true })
  assert.equal(pedidos.length, gravacoes + 1, 'mandou gravar de novo')
  atual = null
  soltar()
  await visivel(dialogo.getByText('O livro foi importado.'))
  assert.equal(new URL(p.url()).pathname, '/', 'o diálogo antigo navegou')
  reterAplicar = undefined

  // Cancelar um envio que o servidor já recebeu; o registro só aparece depois da primeira consulta.
  const sha = createHash('sha256').update(arquivo.buffer).digest('hex')
  const cancelarEnvio = async (depois) => {
    let largar
    reterEnvio = new Promise((r) => (largar = r))
    const chegou = p.waitForRequest((r) => r.method() === 'POST' && r.url().includes('/api/importacoes?'))
    await escolher()
    await chegou
    setTimeout(depois, 700)
    await botao(dialogo, 'Cancelar').click()
    return () => (largar(), (reterEnvio = undefined))
  }
  apagadas.length = 0
  let largar = await cancelarEnvio(() => (atual = importacao('convertendo', { id: 'c'.repeat(32), sha256: sha })))
  await visivel(dialogo.getByLabel(/Arquivo do livro/))
  assert.deepEqual(apagadas, ['c'.repeat(32)])
  largar()
  // A que já existia antes do envio, mesmo sendo do mesmo arquivo, fica.
  await botao(dialogo, 'Fechar').click()
  await abrir()
  await visivel(dialogo.getByLabel(/Arquivo do livro/))
  atual = importacao('convertendo', { id: 'd'.repeat(32), sha256: sha })
  apagadas.length = 0
  largar = await cancelarEnvio(() => {})
  await visivel(dialogo.getByRole('status').getByText('Convertendo redes.md', { exact: false }))
  assert.deepEqual(apagadas, [])
  largar()
  passo('importar livro: conversor desligado e, simulados, andamento, prévia, edições, erros e gravação')
}

const modo = process.argv[2]
const pagina = await sessao()
try {
  await { 'sem-cofre': semCofre, completo, espera, espacos, gente, teclado, novo, aberto, config, livros }[modo](pagina)
} catch (e) {
  problemas.push(e.message.split('\n').slice(0, 8).join('\n'))
  await pagina.screenshot({ path: `${CAPTURAS}/falha-${modo}.png` })
}
await navegador.close()
console.log(`respostas de erro provocadas: ${[...esperados].map(([s, n]) => `${s}×${n}`).join(' ') || 'nenhuma'}`)
if (contrasteIncerto.size) console.log(`contraste que o axe não decidiu: ${[...contrasteIncerto]}`)
for (const x of new Set(problemas)) console.log(`FALHOU ${x}`)
process.exit(problemas.length ? 1 : 0)
