// Roteiro das telas num navegador de verdade. Rodar por testes/telas.sh.
import assert from 'node:assert/strict'
import AxeBuilder from '@axe-core/playwright'
import { chromium } from 'playwright'
import { readFileSync } from 'node:fs'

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
    const status = m.text().match(/status of (401|404|409|422|428|503)/)?.[1]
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
const info = (p, titulo) => p.getByRole('article', { name: titulo, exact: true })
const lateral = (p) => p.getByRole('navigation', { name: 'Canais e seções' })
const visivel = (l) => l.first().waitFor()

async function irAoCanal(p, nome) {
  await lateral(p).getByRole('link', { name: new RegExp(`^(restrito )?${nome}$`) }).click()
  await visivel(p.getByRole('heading', { level: 1, name: new RegExp(nome) }))
}

async function entrar(p, senha = SENHA) {
  await campo(p, 'Usuário').fill(LOGIN)
  await p.getByLabel('Senha', { exact: true }).fill(senha)
  await botao(p, 'Entrar').click()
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
      [document.documentElement, ...document.querySelectorAll('.centro, .lateral, .painel, .rolagem-canal, .folha, .pe, dialog[open]')]
        .filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName))
    if (sobra.length) problemas.push(`rolagem lateral em ${tela} ${width}: ${sobra}`)
    await p.screenshot({ path: `${CAPTURAS}/${tela}-${width}.png` })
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

/** Enviar e Cancelar na tela, e nenhum campo focado por Tab fica por baixo deles. */
async function envioSempreVisivel(p, form) {
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    await p.setViewportSize({ width, height })
    for (const nome of ['Enviar', 'Cancelar']) {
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

/** Responde à próxima confirmação do navegador e devolve o texto dela. */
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

function confirmacao(p, aceitar = true) {
  return new Promise((resolve) =>
    p.once('dialog', async (d) => {
      await (aceitar ? d.accept() : d.dismiss())
      resolve(d.message())
    }),
  )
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
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  passo('entrar, com recusa de senha errada')

  await capturar(p, 'canal-vazio')
  await campo(p, 'Escrever em #geral').fill('Roteador da recepção ||Sem-Cofre-123||')
  await visivel(p.getByText('Ao enviar, vai para o cofre'))
  await p.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  await campo(p, 'Escrever em #geral').press('Enter')
  await visivel(p.getByText('cofre indisponível'))
  assert.equal(await campo(p, 'Escrever em #geral').inputValue(), 'Roteador da recepção ||Sem-Cofre-123||')
  passo('sem cofre: senha entre || é recusada e o texto fica')

  await lateral(p).getByRole('link', { name: 'Segredos' }).click()
  await visivel(p.getByRole('heading', { name: 'Segredos' }))
  await capturar(p, 'segredos-sem-cofre')
  passo('tela de segredos sem cofre')
}

async function completo(p) {
  await p.goto('/')
  await entrar(p)
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))

  await botao(p, '+ Novo grupo').click()
  await campo(p, 'Nome').fill('Obras')
  await botao(p, 'Salvar').click()
  await botao(p, 'Novo canal em Obras').click()
  await campo(p, 'Nome').fill('reforma')
  await botao(p, 'Salvar').click()
  await botao(p, 'Novo canal em Obras').click()
  await campo(p, 'Nome').fill('orçamentos')
  await capturar(p, 'admin-canal')
  await botao(p, 'Salvar').click()
  await irAoCanal(p, 'orçamentos')
  await botao(p, 'Quem acessa').click()
  const acesso = p.getByRole('dialog', { name: 'Quem acessa #orçamentos' })
  await acesso.getByRole('radio', { name: 'Só quem eu escolher' }).check()
  await acesso.getByLabel('Dar acesso a').selectOption({ label: 'Equipe lastro-direcao' })
  await botao(acesso, 'Salvar').click()
  await confirmarSenha(p)
  await confirmarPrevia(p)
  await visivel(lateral(p).getByRole('link', { name: 'restrito orçamentos' }))
  passo('criar grupo, canal aberto e canal restrito')

  await irAoCanal(p, 'reforma')
  const caixa = campo(p, 'Escrever em #reforma')
  await caixa.fill('Início da obra na sala 3')
  await caixa.press('Shift+Enter')
  await caixa.pressSequentially('Desligar o rack antes.')
  await caixa.press('Enter')
  await visivel(info(p, 'Início da obra na sala 3').getByText('Desligar o rack antes.'))
  assert.equal(await caixa.inputValue(), '')
  passo('enviar pela caixa com Enter')

  await caixa.fill('Acesso ao roteador novo')
  await botao(p, 'Nova informação em blocos').click()
  const form = p.getByRole('form', { name: 'Nova informação' })
  assert.equal(await campo(form, 'Título').inputValue(), 'Acesso ao roteador novo')
  await campo(form, 'Texto do bloco 1').fill('Painel pela rede interna.')
  await botao(form, '+ Campos').click()
  await campo(form, 'Nome do campo 1 do bloco 2').fill('IP')
  await campo(form, 'Valor do campo 1 do bloco 2').fill('10.0.0.1')
  await botao(form, '+ Senha').click()
  await form.getByLabel('Valor da senha do bloco 3').fill(SEGREDO)
  await botao(form, '+ Código').click()
  await campo(form, 'Código do bloco 4').fill('ping 10.0.0.1')
  await form.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  // Esc guarda o que foi escrito; o + volta para o mesmo lugar.
  await campo(form, 'Título').press('Escape')
  await botao(p, 'Nova informação em blocos').click()
  assert.equal(await campo(form, 'Código do bloco 4').inputValue(), 'ping 10.0.0.1')
  await botao(form, 'Remover bloco 1').click()
  await botao(form, 'Desfazer').click()
  await envioSempreVisivel(p, form)
  await capturar(p, 'canal-editor')
  await botao(form, 'Enviar').click()
  const nova = info(p, 'Acesso ao roteador novo')
  await visivel(nova.getByText('10.0.0.1').first())
  await visivel(botao(nova, 'Mostrar Senha · Acesso ao roteador novo'))
  assert.ok(!(await p.content()).includes(SEGREDO), 'senha apareceu na página')
  passo('enviar pelo + com Texto, Campos, Senha e Código')

  await caixa.focus()
  await p.evaluate(() => navigator.clipboard.writeText('Equipamento: nobreak\nPatrimônio: 7781\nSenha: Ficha-Colada-55'))
  await caixa.press('Control+V')
  await visivel(form.getByLabel('Valor da senha do bloco 2'))
  await campo(form, 'Título').fill('Ficha do nobreak')
  await form.getByRole('combobox', { name: 'Quem pode ver a senha (equipe)' }).selectOption({ label: 'lastro-redes' })
  await botao(form, 'Enviar').click()
  await visivel(botao(info(p, 'Ficha do nobreak'), 'Mostrar Senha · Ficha do nobreak'))
  passo('colar ficha abre os blocos já separados')

  await caixa.fill('a || b || c')
  await visivel(p.getByText('Ao enviar, vai para o cofre'))
  await caixa.fill('')
  await caixa.fill('Senha: em-claro-123')
  await campo(p, 'Escrever em #reforma').press('Enter')
  await visivel(p.getByText('Parece senha em claro'))
  await caixa.fill(`Anotei a senha ${SEGREDO} aqui`)
  await caixa.press('Enter')
  await visivel(p.getByRole('link', { name: 'Ir para Segredos' }))
  await caixa.fill('')
  passo('aviso do que vai para o cofre, senha em claro e senha barrada')

  // A confirmação feita ao restringir o canal ainda vale: entrar de novo para vê-la pedida aqui.
  await botao(p, 'Sair').click()
  await entrar(p)
  await irAoCanal(p, 'reforma')
  await botao(nova, 'Mostrar Senha · Acesso ao roteador novo').click()
  await confirmarSenha(p)
  await visivel(nova.getByText(SEGREDO))
  await botao(nova, 'Esconder Senha · Acesso ao roteador novo').click()
  await botao(nova, 'Copiar Senha · Acesso ao roteador novo').click()
  await visivel(nova.getByText('Copiado.'))
  assert.equal(await p.evaluate(() => navigator.clipboard.readText()), SEGREDO)
  passo('mostrar e copiar o segredo guardado')

  await nova.hover()
  await botao(nova, 'Editar Acesso ao roteador novo').click()
  const edicao = p.getByRole('form', { name: 'Editar Acesso ao roteador novo' })
  await campo(edicao, 'Valor do campo 1 do bloco 2').fill('10.0.0.2')
  await campo(edicao, 'Motivo da mudança (opcional)').fill('endereço mudou')
  await botao(edicao, 'Salvar').click()
  await botao(nova, '(editado)').click()
  await visivel(nova.getByText('IP: 10.0.0.2'))
  await capturar(p, 'canal-editado')
  await nova.getByRole('link', { name: 'Abrir comparação' }).click()
  await visivel(p.getByRole('link', { name: 'Voltar à informação' }))
  await capturar(p, 'comparar')
  passo('editar, (editado) abre o diff no lugar e a comparação')

  await lateral(p).getByRole('link', { name: 'Novidades' }).click()
  await botao(p, 'Ver diff').first().click()
  await visivel(p.getByRole('link', { name: 'Abrir comparação' }))
  await capturar(p, 'novidades')
  passo('ver diff em Novidades')

  await irAoCanal(p, 'reforma')
  await nova.hover()
  await ligacao(nova, 'Histórico de Acesso ao roteador novo').click()
  await capturar(p, 'painel-historico')
  await botao(p, 'Restaurar r1').click()
  await botao(p.getByRole('dialog'), 'Restaurar r1').click()
  const painel = p.getByRole('complementary', { name: 'Informação' })
  await visivel(painel.getByText('10.0.0.1', { exact: true }))
  await capturar(p, 'painel-ler')
  await botao(p, 'Fechar').click()
  passo('restaurar')

  const outra = await sessao()
  await outra.goto('/')
  await entrar(outra)
  await irAoCanal(outra, 'reforma')
  for (const q of [p, outra]) {
    await info(q, 'Início da obra na sala 3').hover()
    await botao(info(q, 'Início da obra na sala 3'), 'Editar Início da obra na sala 3').click()
  }
  const editor = (q) => q.getByRole('form', { name: 'Editar Início da obra na sala 3' })
  await campo(editor(p), 'Texto do bloco 1').fill('Texto da primeira sessão.')
  await campo(editor(outra), 'Texto do bloco 1').fill('Texto da segunda sessão.')
  await botao(editor(p), 'Salvar').click()
  await visivel(info(p, 'Início da obra na sala 3').getByText('Texto da primeira sessão.'))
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
  await visivel(info(outra, 'Início da obra na sala 3').getByText('Texto da segunda sessão.'))
  await outra.context().close()
  passo('conflito entre duas sessões sem perder texto')

  await caixa.fill('<img src=x onerror="console.error(\'XSS\')"> [clique](javascript:console.error(1)) <script>console.error(2)</script>')
  await caixa.press('Enter')
  const html = p.locator('article.info').last()
  await visivel(html.getByText('clique').first())
  assert.equal(await html.locator('img, script, a[href^="javascript:" i]').count(), 0)
  await html.getByText('clique').last().click()
  passo('HTML e javascript: não executam')

  const restricao = p.getByRole('dialog', { name: 'Quem acessa #reforma' })
  await botao(p, 'Quem acessa').click()
  await restricao.getByRole('radio', { name: 'Só quem eu escolher' }).check()
  await restricao.getByLabel('Dar acesso a').selectOption({ label: 'Equipe lastro-redes' })
  await botao(restricao, 'Salvar').click()
  // A senha foi confirmada há pouco: vem direto a prévia.
  await confirmarPrevia(p)
  await visivel(lateral(p).getByRole('link', { name: 'restrito reforma' }))
  await botao(p, 'Quem acessa').click()
  await restricao.getByRole('radio', { name: /Os mesmos do grupo/ }).check()
  await botao(restricao, 'Salvar').click()
  assert.match(await confirmarPrevia(p, false), /Ganham/)
  await botao(restricao, 'Cancelar').click()
  await visivel(lateral(p).getByRole('link', { name: 'restrito reforma' }))
  passo('restringir e reabrir canal mostram quem ganha e quem perde')

  await p.keyboard.press('Control+k')
  await campo(p, 'Nome do canal').fill('switch')
  await capturar(p, 'troca-rapida')
  await campo(p, 'Nome do canal').press('Enter')
  await visivel(info(p, 'Mapa de VLANs'))
  await visivel(p.getByText('(desativado)').first())
  await capturar(p, 'canal')
  await p.setViewportSize({ width: 390, height: 844 })
  await botao(p, 'Menu').click()
  await p.screenshot({ path: `${CAPTURAS}/menu-390.png` })
  await acessivel(p, 'menu 390')
  await botao(p, 'Menu').click()
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('Ctrl+K troca de canal; 40 canais em 4 grupos')

  await irAoCanal(p, 'avisos')
  await p.context().clearCookies()
  await campo(p, 'Escrever em #avisos').fill('Escrito antes de a sessão vencer')
  await campo(p, 'Escrever em #avisos').press('Enter')
  await campo(p, 'Usuário').waitFor()
  await entrar(p)
  await campo(p, 'Usuário').waitFor({ state: 'detached' })
  assert.equal(await campo(p, 'Escrever em #avisos').inputValue(), 'Escrito antes de a sessão vencer')
  await campo(p, 'Escrever em #avisos').fill('')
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
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await ate('Pessoas')
  await tecla('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: 'Pessoas' }))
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
  await dialogo('Ir para o canal').waitFor()
  await digitar('servidores')
  await tecla('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: 'servidores' }))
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

  // O colega entra, é obrigado a trocar a senha e vê o canal.
  const c = await sessao()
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
  await visivel(c.getByRole('heading', { level: 1, name: 'geral' }))
  await irAoCanal(c, 'servidores')
  assert.equal(await botao(c, 'Quem acessa').count(), 0, 'quem só escreve não muda o acesso')
  await c.context().close()
  passo('o colega troca a senha recebida e vê o canal')

  await p.getByRole('navigation', { name: 'Canais e seções' }).getByRole('link', { name: 'Pessoas' }).click()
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

  await lateral(p).getByRole('link', { name: 'Segredos' }).click()
  await p.getByRole('button', { name: /^Quem revela/ }).first().click()
  const revela = p.getByRole('dialog').last()
  await revela.waitFor()
  await capturar(p, 'quem-revela')
  await botao(revela, 'Cancelar').click()
  passo('telas de pessoas, equipes, papéis e quem revela sem rolagem lateral nem falha de acessibilidade')
}

async function teclado(p) {
  const tecla = (t) => p.keyboard.press(t)
  const digitar = (t) => p.keyboard.type(t)
  const focado = () => p.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.id)
  const ate = (nome) => ateComTab(p, nome)

  await p.goto('/')
  await campo(p, 'Usuário').waitFor()
  await digitar(LOGIN)
  await tecla('Tab')
  await digitar(SENHA)
  await tecla('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await tecla('Control+k')
  await p.getByRole('dialog', { name: 'Ir para o canal' }).waitFor()
  await digitar('switches')
  await tecla('Enter')
  await visivel(info(p, 'Mapa de VLANs'))
  await ate('Escrever em #switches')
  await digitar('Enviado só pelo teclado')
  await tecla('Enter')
  await visivel(info(p, 'Enviado só pelo teclado'))
  await tecla('ArrowUp')
  await visivel(p.getByRole('form', { name: 'Editar Enviado só pelo teclado' }))
  await ate('Texto do bloco 1')
  await digitar('Editado pelo teclado.')
  await tecla('Control+Enter')
  await visivel(info(p, 'Enviado só pelo teclado').getByText('Editado pelo teclado.'))

  await p.locator('.canal-topo h1').click()
  await tecla('k')
  assert.equal(await focado(), 'Enviado só pelo teclado')
  await tecla('d')
  await visivel(p.getByRole('link', { name: 'Abrir comparação' }))
  await tecla('Escape')
  await p.getByRole('link', { name: 'Abrir comparação' }).waitFor({ state: 'detached' })
  await tecla('k')
  assert.equal(await focado(), 'Porta 12 com perda de pacotes')
  await tecla('j')
  assert.equal(await focado(), 'Enviado só pelo teclado')
  await tecla('/')
  await p.waitForFunction(() => document.activeElement?.id === 'busca')
  await digitar('VLANs')
  await ate('Mapa de VLANs')
  await tecla('Enter')
  await visivel(p.getByRole('complementary', { name: 'Informação' }))
  await tecla('Escape')
  await p.getByRole('complementary', { name: 'Informação' }).waitFor({ state: 'detached' })

  await ate('Nova informação em blocos')
  await tecla('Enter')
  const form = p.getByRole('form', { name: 'Nova informação' })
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
  await visivel(info(p, 'Blocos pelo teclado').getByText('Ramal'))
  passo('só teclado: entrar, trocar de canal, enviar, editar, J/K/D/Esc//, + e blocos')

  const outra = await sessao()
  await outra.goto('/')
  await entrar(outra)
  await visivel(outra.getByRole('heading', { level: 1, name: 'geral' }))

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
  await tecla('Escape')
  await caixa.waitFor({ state: 'detached' })

  await outra.reload()
  await campo(outra, 'Usuário').waitFor()
  await entrar(outra)
  await visivel(outra.getByText('Usuário ou senha não conferem.'))
  await entrar(outra, NOVA_SENHA)
  await visivel(outra.getByRole('heading', { level: 1, name: 'geral' }))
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

  // Entrar.
  await p.goto('/')
  await campo(p, 'Usuário').waitFor()
  await entrar(p)
  let preso
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))

  // 1. Caixa: um envio só, e o que se digita durante o envio fica, mesmo trocando de canal.
  const caixa = campo(p, 'Escrever em #geral')
  preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await caixa.fill('Mensagem com servidor lento')
  await caixa.press('Enter')
  await ocupado(botao(p, 'Enviando…'))
  assert.ok(await botao(p, 'Nova informação em blocos').isDisabled(), '+ durante o envio duplicaria o texto')
  await caixa.press('Enter')
  await caixa.press('Shift+Enter')
  await caixa.pressSequentially('rascunho seguinte')
  await irAoCanal(p, 'avisos')
  await irAoCanal(p, 'geral')
  await ocupado(botao(p, 'Enviando…'))
  await caixa.press('Enter')
  assert.equal(preso.pedidos.length, 1, 'envio duplicado')
  await preso.soltar()
  await visivel(info(p, 'Mensagem com servidor lento'))
  await visivel(botao(p, 'Enviar'))
  assert.equal(await caixa.inputValue(), 'rascunho seguinte')

  preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await caixa.press('Enter')
  await irAoCanal(p, 'avisos')
  const chegou = p.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/api/documentos'))
  await preso.soltar()
  await chegou
  await irAoCanal(p, 'geral')
  await visivel(info(p, 'rascunho seguinte'))
  assert.equal(await caixa.inputValue(), '', 'o que foi enviado voltou para a caixa')
  passo('caixa: Enviando…, um pedido só, sem perder o que se digita nem ao trocar de canal')

  // 2. Demora de 10 s: leitura se cancela; gravação não é abortada nem repetida.
  preso = await segurar(p, 'GET', /\/api\/usuarios$/)
  await lateral(p).getByRole('link', { name: 'Pessoas' }).click()
  await visivel(aviso(p, 'O servidor está demorando a responder'))
  await capturar(p, 'demora-leitura', false)
  await botao(p, 'Cancelar o pedido').click()
  await visivel(p.getByRole('alert').filter({ hasText: 'Cancelado' }))
  await preso.soltar()
  await botao(p, 'Tentar de novo').click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'mferreira' }))

  await irAoCanal(p, 'geral')
  preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await caixa.fill('Gravação que demora')
  await caixa.press('Enter')
  await visivel(aviso(p, 'Pode já ter sido salvo'))
  assert.equal(await botao(p, 'Cancelar o pedido').count(), 0, 'gravação não pode ser abortada')
  assert.equal(await ligacao(p, 'Conferir em outra aba').first().getAttribute('target'), '_blank')
  assert.equal(await caixa.inputValue(), 'Gravação que demora')
  await capturar(p, 'demora-gravacao', false)
  await preso.soltar()
  await visivel(info(p, 'Gravação que demora'))
  await aviso(p, 'Pode já ter sido salvo').waitFor({ state: 'detached' })
  assert.equal(preso.pedidos.length, 1)

  // Conexão que cai no meio da gravação.
  quedaProvocada = true
  let tentativas = 0
  await p.route(/\/api\/documentos$/, (rota) => (rota.request().method() === 'POST' ? (tentativas++, rota.abort()) : rota.fallback()))
  await caixa.fill('Gravação sem resposta')
  await caixa.press('Enter')
  await visivel(p.getByRole('alert').filter({ hasText: 'pode já ter sido salvo' }))
  await visivel(ligacao(p, 'Conferir em outra aba'))
  await p.waitForTimeout(1500)
  assert.equal(tentativas, 1, 'tentou de novo sozinho')
  assert.equal(await caixa.inputValue(), 'Gravação sem resposta')
  await p.unroute(/\/api\/documentos$/)
  quedaProvocada = false
  await caixa.fill('')
  passo('demora: aviso em 10 s, leitura cancelável, gravação sem abortar nem repetir')

  // 3. Botões ocupados e reação ao toque.
  const nova = await sessao()
  await nova.goto('/')
  preso = await segurar(nova, 'POST', /\/api\/sessao\/local$/)
  await entrar(nova)
  await ocupado(botao(nova, 'Entrando…'))
  await preso.soltar()
  await visivel(nova.getByRole('heading', { level: 1, name: 'geral' }))
  await nova.context().close()
  await botao(p, '+ Novo grupo').click()
  await campo(p, 'Nome').fill('Plantão')
  preso = await segurar(p, 'POST', /\/api\/categorias$/)
  await botao(p, 'Salvar').click()
  await ocupado(botao(p, 'Salvando…'))
  await campo(p, 'Nome').press('Enter')
  assert.equal(preso.pedidos.length, 1)
  await preso.soltar()
  await p.getByRole('dialog').waitFor({ state: 'detached' })

  await botao(p, 'Nova informação em blocos').click()
  const form = p.getByRole('form', { name: 'Nova informação' })
  await campo(form, 'Título').fill('Pelo editor, devagar')
  await campo(form, 'Texto do bloco 1').fill('texto')
  preso = await segurar(p, 'POST', /\/api\/documentos$/)
  await botao(form, 'Enviar').click()
  await ocupado(botao(form, 'Enviando…'))
  assert.ok(await campo(form, 'Título').isDisabled(), 'campo aceita texto durante o envio')
  assert.ok(await campo(form, 'Texto do bloco 1').isDisabled())
  assert.ok(await botao(form, 'Cancelar').isDisabled())
  // Trocar de canal no meio não destrava nem perde o rascunho.
  await irAoCanal(p, 'avisos')
  await irAoCanal(p, 'geral')
  assert.ok(await campo(form, 'Título').isDisabled(), 'editor reaberto destravado durante o envio')
  await preso.soltar()
  await visivel(info(p, 'Pelo editor, devagar'))
  await form.waitFor({ state: 'detached' })

  quedaProvocada = true
  await p.route(/\/api\/documentos$/, (rota) => (rota.request().method() === 'POST' ? rota.abort() : rota.fallback()))
  await botao(p, 'Nova informação em blocos').click()
  await campo(form, 'Título').fill('Que falha')
  const bloco = campo(form, 'Texto do bloco 1')
  await bloco.fill('não pode sumir')
  await bloco.press('Control+Enter')
  await visivel(p.getByRole('alert').filter({ hasText: 'pode já ter sido salvo' }))
  await p.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Texto do bloco 1')
  assert.equal(await bloco.inputValue(), 'não pode sumir')
  assert.equal(await campo(form, 'Título').inputValue(), 'Que falha')
  await p.unroute(/\/api\/documentos$/)
  quedaProvocada = false
  p.once('dialog', (d) => d.accept())
  await botao(form, 'Cancelar').click()

  const enviar = botao(p, 'Enviar')
  const filtro = () => enviar.evaluate((e) => [getComputedStyle(e).filter, getComputedStyle(e).transitionDuration])
  await enviar.hover()
  assert.equal((await filtro())[0], 'none')
  await p.mouse.down()
  const [apertado, transicao] = await filtro()
  await p.mouse.up()
  assert.notEqual(apertado, 'none', 'sem reação ao apertar')
  assert.equal(transicao, '0s')
  await p.emulateMedia({ reducedMotion: 'reduce' })
  assert.equal((await filtro())[1], '0s')
  await p.emulateMedia({ reducedMotion: null })
  passo('botões: texto e aria-busy enquanto processa, reação imediata ao apertar')

  // 4. Cada campo é conferido ao sair dele.
  let pedidos = 0
  const contar = (r) => r.method() === 'POST' && (pedidos += 1)
  p.on('request', contar)
  await botao(p, '+ Novo grupo').click()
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
  await botao(p, 'Novo canal em Obras').click()
  await campo(p, 'Nome').press('Tab')
  await invalido(campo(p, 'Nome'), /Dê um nome/)
  await botao(p.getByRole('dialog'), 'Cancelar').click()

  await lateral(p).getByRole('link', { name: 'Segredos' }).click()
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
  await irAoCanal(p, 'geral')
  const alvo = info(p, 'Gravação que demora')
  await alvo.hover()
  await visivel(botao(alvo, 'Editar Gravação que demora'))
  await visivel(ligacao(alvo, 'Histórico de Gravação que demora'))
  const mais = botao(alvo, 'Mais ações de Gravação que demora')
  const copiar = botao(alvo, 'Copiar link de Gravação que demora')
  assert.equal(await mais.getAttribute('aria-expanded'), 'false')
  assert.equal(await copiar.count(), 0)
  await mais.focus()
  await p.keyboard.press('Enter')
  assert.equal(await mais.getAttribute('aria-expanded'), 'true')
  await visivel(botao(alvo, 'Mover Gravação que demora'))
  await visivel(botao(alvo, 'Arquivar Gravação que demora'))
  await capturar(p, 'mais')
  await mais.focus()
  await p.keyboard.press('Tab')
  assert.ok(await copiar.evaluate((e) => e === document.activeElement))
  await p.keyboard.press('Escape')
  await copiar.waitFor({ state: 'detached' })
  assert.ok(await mais.evaluate((e) => e === document.activeElement), 'Esc não devolveu o foco')
  await mais.click()
  await p.locator('.canal-topo h1').click()
  await copiar.waitFor({ state: 'detached' })
  passo('Mais: teclado, Esc devolve o foco, clique fora fecha')

  const toque = await sessao({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })
  await toque.goto('/')
  await entrar(toque)
  const nele = info(toque, 'Gravação que demora')
  const maisToque = botao(nele, 'Mais ações de Gravação que demora')
  await maisToque.tap()
  assert.ok((await botao(nele, 'Mover Gravação que demora').boundingBox()).height >= 44)
  await acessivel(toque, 'mais no toque')
  await toque.screenshot({ path: `${CAPTURAS}/mais-toque-390.png` })
  await botao(nele, 'Mover Gravação que demora').tap()
  await botao(toque.getByRole('dialog'), 'Cancelar').tap()
  await toque.getByRole('dialog').waitFor({ state: 'detached' })
  assert.ok(await maisToque.evaluate((e) => e === document.activeElement), 'diálogo não devolveu o foco para Mais')
  await maisToque.tap()
  preso = await segurar(toque, 'PUT', /\/arquivado$/)
  await botao(nele, 'Arquivar Gravação que demora').tap()
  await ocupado(botao(nele, 'Arquivando Gravação que demora'))
  await preso.soltar()
  await visivel(toque.getByText('“Gravação que demora” arquivada.'))
  await toque.context().close()
  passo('Mais no toque: alvos de 44 px, Mover e Arquivar')
}

/** Dois espaços. Só há conta local aqui: o que o não administrador vê é simulado na resposta. */
async function espacos(p) {
  const botaoEspaco = (nome) => p.getByRole('group', { name: 'Espaço' }).getByRole('button', { name: nome, exact: true })
  const marcado = async (nome) => {
    assert.equal(await botaoEspaco(nome).getAttribute('aria-pressed'), 'true')
    // Marcado por mais que a cor.
    assert.notEqual(await botaoEspaco(nome).evaluate((e) => getComputedStyle(e).boxShadow), 'none')
  }
  await p.goto('/')
  await entrar(p)
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await marcado('Humanos')

  await botaoEspaco('IA').click()
  await visivel(p.getByRole('heading', { name: 'O espaço IA está vazio' }))
  await marcado('IA')
  assert.equal(await lateral(p).getByRole('link', { name: 'geral', exact: true }).count(), 0)
  await capturar(p, 'ia-vazio')

  await botao(p, '+ Novo grupo').click()
  const dialogo = p.getByRole('dialog')
  assert.equal(await dialogo.getByRole('button', { name: /Quem acessa/ }).count(), 0)
  await campo(dialogo, 'Nome').fill('Rascunhos')
  await botao(dialogo, 'Salvar').click()
  await botao(p, 'Novo canal em Rascunhos').click()
  assert.equal(await dialogo.getByRole('button', { name: /Quem acessa/ }).count(), 0)
  assert.deepEqual(await dialogo.getByRole('combobox', { name: 'Grupo' }).locator('option').allInnerTexts(), ['Rascunhos'])
  await campo(dialogo, 'Nome').fill('notas')
  await botao(dialogo, 'Salvar').click()
  await irAoCanal(p, 'notas')
  const caixa = campo(p, 'Escrever em #notas')
  await caixa.fill('Resumo gerado sobre os switches')
  await caixa.press('Enter')
  const nota = info(p, 'Resumo gerado sobre os switches')
  await visivel(nota.getByText('não revisado'))
  await visivel(p.getByText('só quem cuida do espaço IA'))
  await capturar(p, 'ia-canal')

  // Cada espaço lembra o seu canal; endereço direto abre no espaço dele.
  await botaoEspaco('Humanos').click()
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await irAoCanal(p, 'avisos')
  await botaoEspaco('IA').click()
  await visivel(p.getByRole('heading', { level: 1, name: 'notas' }))
  const endereco = new URL(p.url()).pathname
  await botaoEspaco('Humanos').click()
  await visivel(p.getByRole('heading', { level: 1, name: 'avisos' }))
  await p.goto(endereco)
  await visivel(p.getByRole('heading', { level: 1, name: 'notas' }))
  await marcado('IA')

  // Ctrl+K, busca e Novidades cobrem os dois espaços e dizem quando é da IA.
  await p.keyboard.press('Control+k')
  await campo(p, 'Nome do canal').fill('notas')
  await visivel(p.getByRole('dialog').getByRole('button', { name: /notas.*IA/ }))
  await p.keyboard.press('Escape')
  await p.getByRole('searchbox', { name: 'Buscar', exact: true }).fill('switches')
  await visivel(lateral(p).getByRole('link', { name: /Resumo gerado.*IA/ }))
  await p.getByRole('searchbox', { name: 'Buscar', exact: true }).fill('')
  await lateral(p).getByRole('link', { name: 'Novidades' }).click()
  await visivel(p.getByRole('link', { name: '#notas (IA)' }))
  await marcado('IA')
  passo('espaço IA: vazio explicado, sem "quem vê", selo, um canal lembrado por espaço')

  // Mover nos dois sentidos pede confirmação.
  await irAoCanal(p, 'notas')
  const mover = async (q, titulo, destino, aceitar) => {
    await info(q, titulo).hover()
    await botao(info(q, titulo), `Mais ações de ${titulo}`).click()
    await botao(info(q, titulo), `Mover ${titulo}`).click()
    await q.getByRole('combobox', { name: 'Canal de destino' }).selectOption({ label: destino })
    await botao(q.getByRole('dialog', { name: 'Mover informação' }), 'Mover').click()
    return confirmarPrevia(q, aceitar)
  }
  const titulo = 'Resumo gerado sobre os switches'
  const paraHumano = await mover(p, titulo, 'avisos', false)
  assert.match(paraHumano, /Ganham/)
  assert.match(paraHumano, /revisões antigas/)
  assert.match(paraHumano, /quem revisou/)
  await botao(p.getByRole('dialog', { name: 'Mover informação' }), 'Cancelar').click()
  await mover(p, titulo, 'avisos', true)
  await nota.waitFor({ state: 'detached' })
  await botaoEspaco('Humanos').click()
  await irAoCanal(p, 'avisos')
  await visivel(nota)
  assert.equal(await nota.getByText('não revisado').count(), 0)
  assert.match(await mover(p, titulo, 'notas', true), /Perdem/)
  await nota.waitFor({ state: 'detached' })
  passo('mover entre os espaços pede confirmação nos dois sentidos')

  await lateral(p).getByRole('link', { name: 'Pessoas' }).click()
  await visivel(p.getByRole('listitem').filter({ hasText: 'mferreira' }))
  assert.equal(await p.getByRole('main').getByRole('listitem').filter({ hasText: LOGIN }).count(), 0, 'emergência em Pessoas')

  await lateral(p).getByRole('link', { name: 'Registros' }).click()
  await visivel(p.getByRole('heading', { level: 1, name: 'Registros' }))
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
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('registros: estado, filtro, CSV sem senha, vazio, teclado e 390')

  // Só teclado.
  await p.goto('/')
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await botaoEspaco('IA').focus()
  await p.keyboard.press('Enter')
  await visivel(p.getByRole('heading', { level: 1, name: 'notas' }))
  await marcado('IA')
  await p.keyboard.press('Shift+Tab')
  await p.keyboard.press('Space')
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await marcado('Humanos')
  await p.setViewportSize({ width: 390, height: 844 })
  await botao(p, 'Menu').click()
  await botaoEspaco('IA').click()
  await marcado('IA')
  await p.screenshot({ path: `${CAPTURAS}/ia-menu-390.png` })
  await acessivel(p, 'menu IA 390')
  assert.ok((await botaoEspaco('IA').boundingBox()).height >= 44)
  await p.setViewportSize({ width: 1440, height: 900 })
  passo('troca de espaço por mouse e teclado, 1440 e 390')

  const comum = await sessao()
  await comum.route(/\/api\/sessao(\/local)?$/, async (rota) => {
    const r = await rota.fetch()
    if (!r.ok()) return rota.fulfill({ response: r })
    await rota.fulfill({ response: r, json: { ...(await r.json()), admin: false, poderes: [] } })
  })
  await comum.goto('/')
  await entrar(comum)
  await visivel(comum.getByRole('heading', { level: 1, name: 'geral' }))
  assert.equal(await comum.getByRole('group', { name: 'Espaço' }).count(), 0)
  await comum.goto('/ia')
  await visivel(comum.getByRole('heading', { name: 'Não encontrado' }))
  assert.equal(await lateral(comum).getByRole('link', { name: 'Registros' }).count(), 0)
  await comum.context().close()
  passo('quem não é administrador vê a lateral sem os botões')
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
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
  await campo(p, 'Escrever em #geral').fill('A primeira página, escrita sem certificado')
  await campo(p, 'Escrever em #geral').press('Enter')
  await visivel(p.getByRole('article').filter({ hasText: 'A primeira página' }))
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
  passo('do zero em http://localhost: criar a conta e escrever a primeira página')
}

/** `AUTH_MODE=none`: entra sem senha, e mostrar segredo continua pedindo. */
async function aberto(p) {
  await p.goto('/')
  await visivel(p.getByRole('heading', { level: 1, name: 'geral' }))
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

const modo = process.argv[2]
const pagina = await sessao()
try {
  await { 'sem-cofre': semCofre, completo, espera, espacos, gente, teclado, novo, aberto }[modo](pagina)
} catch (e) {
  problemas.push(e.message.split('\n').slice(0, 8).join('\n'))
  await pagina.screenshot({ path: `${CAPTURAS}/falha.png` })
}
await navegador.close()
console.log(`respostas de erro provocadas: ${[...esperados].map(([s, n]) => `${s}×${n}`).join(' ') || 'nenhuma'}`)
if (contrasteIncerto.size) console.log(`contraste que o axe não decidiu: ${[...contrasteIncerto]}`)
for (const x of new Set(problemas)) console.log(`FALHOU ${x}`)
process.exit(problemas.length ? 1 : 0)
