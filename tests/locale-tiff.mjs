import assert from 'node:assert/strict'
import { resolve } from 'node:path'

export async function checkLocaleTiff({ browser, url }) {
  const context = await browser.newContext({ locale: 'en-US' })
  const page = await context.newPage()
  const errors = [], engines = []
  page.on('pageerror', e => errors.push(e.message))
  context.on('request', req => { if (/raster.*\.wasm/.test(req.url())) engines.push(req.url()) })
  const open = file => page.locator('#file').setInputFiles(file)
  const prefs = page.locator('#preferences')
  const language = prefs.locator('#pref-language')
  const fileName = '保存.md', body = '# 设置\n\n保存，阅读，然后打开文件。'
  async function waitLang(lang) { await page.waitForFunction(lang => document.documentElement.lang === lang, lang) }
  async function shownPage(n) {
    await page.waitForFunction(n => {
      const pane = document.querySelector('.pane:not([hidden]) .tiff-pane'), canvas = pane?.querySelector('canvas')
      return canvas && !canvas.hidden && canvas.width === 640 && pane.querySelector('input').value === String(n)
    }, n)
    return page.locator('.tiff-pane canvas:visible').evaluate(canvas => {
      const data = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data
      let hash = 0x811c9dc5
      for (const byte of data) hash = Math.imul(hash ^ byte, 0x01000193)
      return hash >>> 0
    })
  }
  try {
    await page.goto(url)
    await page.getByRole('button', { name: 'Open File', exact: true }).waitFor()
    await waitLang('en')
    await open({ name: fileName, mimeType: 'text/markdown', buffer: Buffer.from(body) })
    await page.getByRole('tab', { name: fileName, exact: true }).waitFor()
    await page.getByRole('button', {name: 'Read',exact:true}).click()
    assert.equal(await page.locator('.prose h1').innerText(), '设置')
    await page.keyboard.press('Control+f')
    await page.getByLabel('Find text', {exact:true}).fill('保存')
    await page.getByLabel('Next match', {exact:true}).waitFor()
    await page.keyboard.press('Escape')
    await page.getByRole('button', {name:'Settings',exact:true}).click()
    await prefs.getByLabel('Search settings').fill('wrap')
    await prefs.getByLabel('Word wrap').waitFor()
    await prefs.getByLabel('Search settings').fill('')
    await language.selectOption('zh-Hant')
    await waitLang('zh-Hant')
    await prefs.getByText('恢復上次的目錄', {exact:true}).waitFor()
    await page.keyboard.press('Escape')
    assert.equal(await page.locator('.prose h1').innerText(), '设置')
    assert.equal(await page.locator('#title').innerText(), fileName)
    await page.reload()
    await waitLang('zh-Hant')
    await page.locator('#settings').click()
    assert.equal(await language.inputValue(),'zh-Hant')
    await language.selectOption('system')
    await waitLang('en')
    await page.keyboard.press('Escape')
    assert.equal(engines.length, 0)
    await open(resolve('验收样本/两页扫描件.tiff'))
    const first = await shownPage(1)
    const zoom = page.getByLabel('Page zoom')
    assert.equal(await zoom.inputValue(),'1')
    await zoom.selectOption('width')
    const canvas = page.locator('.tiff-pane canvas:visible')
    await canvas.hover(); await page.keyboard.down('Control'); await page.mouse.wheel(0,-70); await page.keyboard.up('Control')
    await page.waitForFunction(() => Number(document.querySelector('.tiff-pane .page-zoom').value) > 0)
    await page.getByRole('button',{name:'Next page',exact:true}).click()
    const second = await shownPage(2)
    assert.deepEqual([first,second], [3052291212,3414136148])
    assert.ok(await page.getByRole('button',{name:'Next page',exact:true}).isDisabled())
    await page.getByRole('button',{name:'Previous page',exact:true}).click()
    assert.equal(await shownPage(1),first)
    await page.keyboard.press('Control+w')
    await page.getByRole('heading',{name:'No open documents'}).waitFor()
    await open({name:'bad.TIF',mimeType:'image/tiff',buffer:Buffer.from('not a TIFF')})
    await page.getByText(/Could not open TIFF/).waitFor()
    assert.ok(engines.length)
    for (const [name, label] of [['图文笔记.docx','Text and paragraph formatting'], ['物资清单.xlsx','Cell formatting']]) {
      await open(resolve('验收样本', name))
      await page.getByRole('button', {name:'Edit',exact:true}).click()
      const toolbar = page.getByRole('toolbar', {name:label,exact:true})
      await toolbar.getByLabel('Bold',{exact:true}).waitFor()
      await toolbar.getByLabel('Font size (pt)',{exact:true}).waitFor()
      assert.equal(await page.locator('#title').innerText(), name)
      await page.keyboard.press('Control+w')
    }
    await open(resolve('验收样本/图文笔记.pdf'))
    await page.getByLabel('Go to PDF page').waitFor()
    await page.getByRole('button',{name:'Next page',exact:true}).waitFor()
    assert.deepEqual(errors,[])
  } finally { await context.close() }
  for (const [locale, expected] of [['zh-TW','zh-Hant'], ['fr-FR','en']]) {
    const ctx = await browser.newContext({ locale })
    try {
      const p = await ctx.newPage(); await p.goto(url)
      await p.waitForFunction(lang => document.documentElement.lang === lang, expected)
      await p.locator('#settings').click()
      assert.equal(await p.locator('#pref-language').inputValue(),'system')
    } finally { await ctx.close() }
  }
  console.log('Passed: system language, settings search, persistent language switching, document text preservation, offline TIFF pixels, paging, zoom and error handling')
}
