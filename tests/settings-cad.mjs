import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'

export async function checkSettingsCad(app, scratch) {
  const page = await app.context.newPage(),
    errors = [],
    requests = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('request', (r) => requests.push(r.url()))
  const pane = page.locator('.pane:visible'),
    status = page.locator('#status')
  const menu = (role, name) => page.getByRole(role, { name, exact: true })
  async function choose(action, encoding) {
    await page.locator('#encoding').click()
    await menu('menuitem', action).click()
    await menu('menuitemradio', encoding).click()
  }
  const put = (name, buffer) =>
    page.locator('#file').setInputFiles({ name, mimeType: 'application/octet-stream', buffer })
  try {
    await page.goto(app.url)
    await page.locator('#settings').click()
    const prefs = page.locator('#preferences')
    await prefs.getByLabel('热退出').waitFor()
    assert.ok(await prefs.getByLabel('热退出').isChecked())
    assert.equal(await prefs.locator('#settings-nav button').count(), 8)
    await prefs.getByLabel('搜索设置').fill('折行')
    await prefs.getByLabel('自动折行').check()
    await prefs.getByLabel('搜索设置').fill('找不到的字')
    await prefs.getByText('没有匹配的设置。').waitFor()
    await prefs.getByRole('button', { name: '外观', exact: true }).click()
    await prefs.getByLabel('主题', { exact: true }).selectOption('dark')
    assert.equal(await page.locator('html').getAttribute('data-theme'), 'dark')
    await prefs.getByRole('button', { name: '通用', exact: true }).click()
    await prefs.locator('#pref-language').selectOption('zh-Hant')
    assert.equal(await page.locator('#settings-section').textContent(), '通用')
    await prefs.getByText('恢復上次的目錄', { exact: true }).waitFor()
    await prefs.locator('#pref-language').selectOption('zh-CN')
    await page.keyboard.press('Escape')
    await put('字节.txt', Buffer.from([0x63, 0x61, 0x66, 0xe9]))
    await page.locator('#encoding').filter({ hasText: '十六进制' }).waitFor()
    await page.locator('#encoding').focus()
    await page.keyboard.press('Enter')
    await page.keyboard.press('ArrowRight')
    const choices = page.getByRole('menuitemradio')
    assert.equal(await choices.count(), 23)
    await page.keyboard.press('Escape')
    await choose('通过编码重新打开', '西欧 (Windows 1252)')
    await pane.locator('.cm-content').filter({ hasText: 'café' }).waitFor()
    await pane.locator('.cm-content').focus()
    await page.keyboard.press('Control+End')
    await page.keyboard.insertText('🙂')
    await choose('通过编码保存', '西欧 (Windows 1252)')
    await status.filter({ hasText: '无法表示' }).waitFor()
    assert.equal(await page.locator('#encoding').textContent(), 'Windows 1252')
    await pane.locator('.cm-content').filter({ hasText: 'café🙂' }).waitFor()
    page.once('dialog', (d) => d.dismiss())
    await choose('通过编码重新打开', '十六进制')
    await pane.locator('.cm-content').filter({ hasText: 'café🙂' }).waitFor()
    await choose('通过编码重新打开', 'UTF-8')
    await status.filter({ hasText: '无效的 UTF-8' }).waitFor()
    const result = page.waitForEvent('download')
    await choose('通过编码保存', 'UTF-8 BOM')
    const path = join(scratch, 'encoding-result')
    await (await result).saveAs(path)
    assert.deepEqual(await readFile(path), Buffer.from('\ufeffcafé🙂'))
    await choose('通过编码重新打开', '十六进制')
    await pane.locator('pre').filter({ hasText: 'ef bb bf' }).waitFor()
    await choose('通过编码重新打开', 'UTF-8 BOM')
    await pane.locator('.cm-content').filter({ hasText: 'café🙂' }).waitFor()
    assert.ok(await pane.locator('.cm-lineWrapping').count())
    assert.ok(!requests.some((u) => /quireloft_cad.*wasm/.test(u)))
    for (const ext of ['dxf', 'dwg']) {
      await page.locator('#file').setInputFiles(resolve('验收样本', `阅览桌平面图.${ext}`))
      const canvas = pane.locator('canvas.cad-canvas')
      await canvas.waitFor()
      await pane.locator('.cad-percent').filter({ hasText: '100%' }).waitFor()
      async function raster() {
        return canvas.evaluate((c) => {
          const ctx = c.getContext('2d'),
            d = ctx.getImageData(0, 0, c.width, c.height).data
          const bg = Array.from(d.subarray(0, 3))
          let ink = 0,
            hash = 0
          for (let i = 0; i < d.length; i += 4)
            if (d[i] !== bg[0] || d[i + 1] !== bg[1] || d[i + 2] !== bg[2]) {
              ink++
              hash = (hash + i) >>> 0
            }
          return { ink, hash, bg }
        })
      }
      const fit = await raster()
      assert.deepEqual(fit.bg, [0, 0, 0]) // The application theme was set to dark above.
      assert.ok(fit.ink > 500, ext)
      const background = pane.getByRole('combobox', {name: '图纸背景'})
      async function switchBackground(choice) {
        await background.selectOption(choice)
        await page.evaluate(() => new Promise(requestAnimationFrame))
        return raster()
      }
      const light = await switchBackground('light')
      assert.deepEqual(light.bg, [255, 255, 255])
      assert.ok(light.ink > 500, ext)
      assert.deepEqual(await switchBackground('dark'), fit)
      assert.ok((await page.locator('#save').isDisabled()) && (await page.locator('#save-as').isDisabled()))
      assert.ok(await page.locator('#text-controls').isHidden())
      const box = await canvas.boundingBox(),
        cx = box.x + box.width / 2,
        cy = box.y + box.height / 2
      await page.mouse.move(cx, cy)
      await page.mouse.wheel(0, -120)
      await page.waitForFunction(
        () => document.querySelector('.pane:not([hidden]) .cad-percent').textContent !== '100%'
      )
      const zoom = await raster()
      assert.notEqual(zoom.hash, fit.hash)
      await page.mouse.down()
      await page.mouse.move(cx + 43, cy + 25, { steps: 4 })
      await page.mouse.up()
      await page.evaluate(() => new Promise(requestAnimationFrame))
      assert.notEqual((await raster()).hash, zoom.hash)
      await pane.getByRole('button', { name: '适合图纸' }).click()
      await pane.locator('.cad-percent').filter({ hasText: '100%' }).waitFor()
      assert.deepEqual(await raster(), fit)
      await page.keyboard.press('Control+f')
      await pane.getByRole('searchbox').fill('READING')
      await pane.locator('.find-count').filter({ hasText: '1 / 1' }).waitFor()
      await page.keyboard.press('Escape')
    }
    await put('坏图.dwg', Buffer.from('not a drawing'))
    await status.filter({ hasText: '坏图.dwg' }).waitFor()
    await pane.getByText('图纸未能打开', {exact:true}).waitFor()
    assert.equal(await page.getByRole('tab', {name:'坏图.dwg',exact:true}).getAttribute('aria-selected'),'true')
    assert.ok(await page.getByRole('tab', { name: '阅览桌平面图.dwg', exact: true }).count())
    assert.deepEqual(errors, [])
    console.log(
      '通过：设置搜索及即时生效、22 种编码菜单、纠错重读与失败后草稿、十六进制、DWG/DXF 只读预览的真实像素、缩放、平移、查找和坏图恢复'
    )
  } finally {
    await page.close()
  }
}
