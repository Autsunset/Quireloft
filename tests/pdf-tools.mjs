import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { unzipSync } from 'fflate'
import load, { PdfDocument } from '../lib/engine/quireloft_pdf.js'

export async function checkPdfTools(app, dir) {
  await load({
    module_or_path: await readFile(new URL('../lib/engine/quireloft_pdf_bg.wasm', import.meta.url)),
  })
  const p = await app.context.newPage(),
    file = resolve('验收样本/图文笔记.pdf'),
    bytes = await readFile(file)
  const open = async (name) => {
    await p.locator('.pdf-pane').getByRole('button', { name, exact: true }).click()
    return p.getByRole('dialog', { name, exact: true })
  }
  const download = async (d, label) => {
    const done = p.waitForEvent('download')
    await d.getByRole('button', { name: label }).click()
    const file = await done,
      path = join(dir, file.suggestedFilename())
    await file.saveAs(path)
    return readFile(path)
  }
  const original = new PdfDocument(bytes)
  assert.equal(original.open(''), 2)
  try {
    await p.goto(app.url)
    await p.locator('#file').setInputFiles(file)
    const print = await open('打印')
    const preview = print.locator('.pdf-preview-paper'),
      marks = preview.locator('.pdf-watermark text')
    const checkbox = print.getByLabel('自定义水印', { exact: true })
    await preview.locator('canvas').waitFor()
    assert.equal(await checkbox.isChecked(), false)
    assert.equal(await marks.count(), 0)
    await print.locator('.pdf-preview-nav button').last().click()
    await preview.locator('canvas').waitFor()
    const originalCanvas = await preview.locator('canvas').elementHandle()
    await checkbox.check()
    await print.getByLabel('水印文字').fill('内部 <样张> & QA')
    assert.equal(await marks.textContent(), '内部 <样张> & QA')
    assert.ok(await preview.locator('canvas').evaluate((canvas, old) => canvas === old, originalCanvas))
    assert.equal(await print.locator('.pdf-preview-nav span').textContent(), '2 / 2')
    await print.getByLabel('水印颜色').fill('#ff0000')
    await print.getByLabel('不透明度').fill('45')
    assert.equal(await marks.getAttribute('fill'), '#ff0000')
    assert.equal(await marks.getAttribute('fill-opacity'), '0.45')
    await print.getByLabel('水印文字').fill('   ')
    assert.equal(await marks.count(), 0)
    assert.ok(await print.getByRole('button', { name: '打印', exact: true }).isDisabled())
    await print.getByLabel('水印文字').fill('QA')
    await print.getByRole('button', { name: '一张多页', exact: true }).click()
    await marks.nth(1).waitFor()
    assert.equal(await marks.count(), 2)
    await checkbox.uncheck()
    assert.equal(await marks.count(), 0)
    await print.getByRole('button', { name: '取消' }).click()
    let d = await open('文档拆分')
    await d.getByLabel('拆分方式').selectOption('ranges')
    await d.getByLabel('页码', { exact: true }).fill('5')
    await d.getByRole('button', { name: '开始拆分' }).click()
    await d.getByRole('status').filter({ hasText: '页码超出范围' }).waitFor()
    await d.getByLabel('页码', { exact: true }).fill('2,1')
    const split = unzipSync(await download(d, '开始拆分'))
    assert.equal(Object.keys(split).length, 2)
    for (const [i, data] of Object.values(split).entries()) {
      const pdf = new PdfDocument(data)
      assert.equal(pdf.open(''), 1)
      assert.equal(pdf.text_positions(0), original.text_positions(1 - i))
      pdf.free()
    }
    d = await open('文档合并')
    await d.getByRole('checkbox', { name: '图文笔记.pdf', exact: true }).waitFor()
    await d
      .locator('input[type=file]')
      .setInputFiles({ name: '另一份.pdf', mimeType: 'application/pdf', buffer: bytes })
    await d.getByRole('checkbox', { name: '另一份.pdf', exact: true }).waitFor()
    await d.getByRole('button', { name: '下一步' }).click()
    assert.equal(await d.locator('li').count(), 4)
    await d.locator('li').nth(1).getByRole('button', { name: '上移' }).click()
    const merged = new PdfDocument(await download(d, '保存合并 PDF'))
    assert.equal(merged.open(''), 4)
    assert.equal(merged.text_positions(0), original.text_positions(1))
    merged.free()
    d = await open('输出为图片')
    await d
      .locator('input[type=file]')
      .setInputFiles({ name: '另一份.pdf', mimeType: 'application/pdf', buffer: bytes })
    await d.getByRole('checkbox', { name: '另一份.pdf', exact: true }).waitFor()
    await d.getByLabel('清晰度').selectOption('1')
    const images = unzipSync(await download(d, '开始输出'))
    assert.equal(Object.keys(images).length, 4)
    for (const image of Object.values(images))
      assert.equal(Buffer.from(image.subarray(1, 4)).toString(), 'PNG')
    d = await open('输出为图片')
    await d.getByLabel('输出方式').selectOption('long')
    await d.getByLabel('输出格式').selectOption('jpg')
    await d.getByLabel('清晰度').selectOption('1')
    await d.getByLabel('颜色').selectOption('gray')
    const jpeg = await download(d, '开始输出')
    assert.deepEqual([...jpeg.subarray(0, 2)], [255, 216])
    const dims = await p.evaluate(
      async (b) => {
        const i = await createImageBitmap(new Blob([Uint8Array.from(b)]))
        return [i.width, i.height]
      },
      [...jpeg],
    )
    assert.deepEqual(dims, [612, 1584])
    console.log('通过：PDF 拆分范围校验、拆分与合并的文字顺序、跨文件 PNG 批量导出、灰度 JPEG 长图尺寸')
  } finally {
    original.free()
    await p.close()
  }
}
