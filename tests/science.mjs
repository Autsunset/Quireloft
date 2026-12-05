import assert from 'node:assert/strict'
import { readFile, mkdtemp, rm } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { tmpdir } from 'node:os'

export async function checkScientificPreview({ browser, url }) {
  const tmp = await mkdtemp(join(tmpdir(), 'quireloft-science-'))
  const ctx = await browser.newContext({ locale: 'en-US', acceptDownloads: true })
  const page = await ctx.newPage(),
    errors = [],
    assets = []
  page.on('pageerror', (e) => errors.push(e.message))
  ctx.on('request', (req) => assets.push(req.url()))
  const fixture = (n) => resolve('验收样本', n)
  const open = (n) => page.locator('#file').setInputFiles(fixture(n))
  const pane = page.locator('.pane:visible'),
    surface = pane.locator('.tiff-image'),
    canvas = surface.locator('canvas')
  async function ready() {
    await canvas.waitFor()
    await pane.locator('.tiff-pane .notice').waitFor({ state: 'hidden' })
  }
  async function changeAxis(field, value) {
    const control = pane.getByLabel(field, { exact: true })
    if (field === 'C') await control.selectOption(value)
    else {
      await control.fill(value)
      await control.press('Enter')
    }
    await ready()
  }
  async function download(run) {
    const pending = page.waitForEvent('download')
    await run()
    const item = await pending
    const file = join(tmp, item.suggestedFilename())
    await item.saveAs(file)
    return readFile(file)
  }
  async function selectROI(x, y, w, h) {
    const rect = await surface.boundingBox()
    await page.mouse.move(rect.x + x + 0.5, rect.y + y + 0.5)
    await page.mouse.down()
    await page.mouse.move(rect.x + x + w - 0.5, rect.y + y + h - 0.5)
    await page.mouse.up()
  }
  try {
    await page.goto(url)
    await page.getByRole('button', { name: 'Open File', exact: true }).waitFor()
    assert.ok(!assets.some((u) => /\/(editor|markdown)-[\w-]+\.js/.test(u)))
    await open('浮点标定堆栈.tif')
    await ready()
    await changeAxis('C', '2')
    await changeAxis('Z', '3')
    await changeAxis('T', '2')
    await pane.getByRole('button', { name: 'Rectangle ROI' }).click()
    await selectROI(2, 3, 4, 2)
    const result = pane.locator('.tiff-readouts [role=status]')
    await result.filter({ hasText: 'Mean 1200.125' }).waitFor()
    assert.match(await result.textContent(), /Area 1 µm²/)
    const min = pane.getByLabel('Display min')
    await min.fill('-40')
    await min.press('Enter')
    assert.match(await result.textContent(), /Mean 1200.125/)
    await pane.getByRole('button', { name: 'Auto contrast' }).click()
    assert.equal(await min.inputValue(), '1197.5')
    const roi = await download(() => pane.getByRole('button', { name: 'Export ROI' }).click())
    assert.equal(roi.toString('ascii', 0, 4), 'Iout')
    assert.deepEqual(
      [8, 10, 12, 14].map((i) => roi.readUInt16BE(i)),
      [3, 2, 5, 6]
    )
    assert.deepEqual(
      [68, 72, 76].map((i) => roi.readUInt32BE(i)),
      [2, 3, 2]
    )
    assert.deepEqual(
      await download(() => page.locator('#save-as').click()),
      await readFile(fixture('浮点标定堆栈.tif'))
    )
    await open('双通道荧光标样.ome.tif')
    await ready()
    await changeAxis('C', '2')
    await changeAxis('Z', '3')
    await changeAxis('T', '2')
    const r = await surface.boundingBox()
    await page.mouse.move(r.x + 0.5, r.y + 0.5)
    await pane.locator('.tiff-readouts').filter({ hasText: 'Raw value 1210' }).waitFor()
    assert.match(await pane.locator('.tiff-readouts').innerText(), /Z 5 µm/)
    await pane.getByRole('button', { name: 'Composite channels' }).click()
    await ready()
    assert.ok(
      await canvas.evaluate((c) => {
        const p = c.getContext('2d').getImageData(0, 0, c.width, c.height).data
        return p.some((v, i) => i % 4 === 0 && Math.abs(v - p[i + 1]) > 80)
      })
    )
    await open('工业灰度标样.tiff')
    await ready()
    await pane.getByRole('button', { name: 'Rectangle ROI' }).click()
    await selectROI(20, 10, 2, 2)
    await result.filter({ hasText: 'Mean 4097.5' }).waitFor()
    assert.equal(
      await page
        .locator('.pane[hidden] .tiff-pane canvas')
        .evaluateAll((nodes) => nodes.reduce((n, c) => n + c.width * c.height, 0)),
      0
    )
    const chooser = page.locator('#file')
    await chooser.setInputFiles({
      name: 'memory.md',
      mimeType: 'text/markdown',
      buffer: Buffer.from('# Memory\n\nA paragraph.'),
    })
    const editor = pane.locator('.cm-content')
    await editor.focus()
    await page.keyboard.press('Control+End')
    await page.keyboard.insertText(' edited')
    await page.locator('#read').click()
    await pane.locator('.prose').getByText('A paragraph. edited').waitFor()
    assert.equal(await pane.locator('.cm-editor').count(), 0)
    await page.getByRole('tab', { name: '工业灰度标样.tiff', exact: true }).click()
    await ready()
    await page.locator('.pane[hidden] .reading-column').waitFor({ state: 'detached' })
    await page.getByRole('tab', { name: 'memory.md', exact: true }).click()
    await pane.locator('.prose').getByText('A paragraph. edited').waitFor()
    await page.locator('#edit').click()
    await editor.focus()
    await page.keyboard.press('Control+z')
    assert.ok(!(await editor.innerText()).includes('edited'))
    assert.deepEqual(errors, [])
    const pdfName = '图文笔记.pdf'
    await open(pdfName)
    const next = pane.getByRole('button', { name: 'Next page', exact: true })
    await next.click()
    await pane.getByRole('img', { name: 'PDF page 2', exact: true }).waitFor()
    const worker = page.workers().find((w) => w.url().includes('pdf-worker'))
    assert.ok(worker)
    const released = worker.waitForEvent('close', { timeout: 30000 })
    await page.getByRole('tab', { name: 'memory.md', exact: true }).click()
    await released
    await page.getByRole('tab', { name: pdfName, exact: true }).click()
    await pane.getByRole('img', { name: 'PDF page 2', exact: true }).waitFor()
    assert.deepEqual(errors, [])
    console.log(
      'Passed: ImageJ reference ROI, scientific C/Z/T, composite, raw copy, background bitmap release, Markdown undo after remount'
    )
  } finally {
    await ctx.close()
    await rm(tmp, { recursive: true, force: true })
  }
}
