import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { strToU8, unzipSync, zipSync } from 'fflate'

export async function scrollWorkbook(rows) {
  const book = unzipSync(await readFile(resolve('验收样本/物资清单.xlsx')))
  const sheet = Array.from({ length: rows }, (_, i) => {
    const row = i + 1
    const height = row % 17 === 0 ? ' ht="36" customHeight="1"' : ''
    return `<row r="${row}"${height}><c r="A${row}" t="inlineStr"><is><t>记录 ${row}</t></is></c><c r="B${row}"><v>${row}</v></c></row>`
  }).join('')
  book['xl/worksheets/sheet1.xml'] = strToU8(
    `<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>${sheet}</sheetData><mergeCells><mergeCell ref="C63:D66"/></mergeCells></worksheet>`
  )
  return Buffer.from(zipSync(book))
}

export async function checkSheetSelection({ browser, url }) {
  const context = await browser.newContext({ locale: 'zh-CN', permissions: ['clipboard-read'] })
  try {
    const page = await context.newPage()
    await page.goto(url)
    await page.locator('#file').setInputFiles(resolve('验收样本/物资清单.xlsx'))
    const grid = page.locator('.pane:visible .office-grid')
    const cell = (row, col) => grid.locator(`td[data-row="${row}"][data-col="${col}"]`)
    const chosen = () => grid.locator('td[aria-selected=true]').evaluateAll(nodes =>
      nodes.map(node => `${node.dataset.row}/${node.dataset.col}`))
    async function drag(from, to) {
      const a = await from.boundingBox(), b = await to.boundingBox()
      await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2)
      await page.mouse.down()
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 6 })
      await page.mouse.up()
    }
    async function copy() {
      await page.keyboard.press('Control+c')
      return (await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n')
    }

    await cell(3, 3).waitFor()
    await drag(cell(3, 3), cell(2, 2))
    assert.deepEqual(await chosen(), ['2/2', '2/3', '3/2', '3/3'])
    assert.equal(await page.evaluate(() => getSelection().toString()), '')
    assert.equal(await copy(), '数量\t品名\n2\t花盆')
    await page.keyboard.press('Escape')
    assert.deepEqual(await chosen(), ['3/3'])

    await page.locator('#edit').click()
    await cell(3, 1).click()
    const input = page.locator('.pane:visible .cell-input')
    assert.equal(await input.evaluate(node => document.activeElement === node), true)
    await input.fill('甲\t"乙"\n丙')
    await page.keyboard.press('Enter')
    await cell(3, 1).filter({ hasText: '丙' }).waitFor()
    await drag(cell(3, 2), cell(1, 1))
    assert.deepEqual(await chosen(), ['1/1', '2/1', '2/2', '2/3', '3/1', '3/2', '3/3'])
    assert.equal(await copy(), '花园物资\t\t\n编号\t数量\t品名\n"甲\t""乙""\n丙"\t2\t花盆')

    await page.locator('#file').setInputFiles({
      name: '滚动测试.xlsx', mimeType: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
      buffer: await scrollWorkbook(2000),
    })
    const scroll = grid.locator('..')
    await cell(3, 1).waitFor()
    const initial = await cell(3, 1).boundingBox()
    await page.mouse.move(initial.x + 10, initial.y + 10)
    await page.mouse.down()
    const bounds = await scroll.boundingBox()
    await scroll.evaluate(node => { node.scrollTop = 2900 })
    await cell(100, 1).waitFor()
    const end = await grid.locator('td[data-col="2"]').evaluateAll(nodes => {
      const area = nodes[0].closest('.office-scroll').getBoundingClientRect()
      const cell = nodes.find(node => {
        const bounds = node.getBoundingClientRect()
        return bounds.top > area.top + 70 && bounds.bottom < area.bottom - 25
      })
      const { x, y } = cell.getBoundingClientRect()
      return { x: x + 10, y: y + 10, row: +cell.dataset.row }
    })
    assert.ok(end.row > 96 && end.y < bounds.y + bounds.height)
    await page.mouse.move(end.x, end.y)
    await page.mouse.up()
    await page.keyboard.press('Control+c')
    // A range spanning unloaded rows prepares its clipboard data asynchronously.
    await page.waitForFunction(async count =>
      (await navigator.clipboard.readText()).split(/\r?\n/).length === count, end.row - 2)
    const lines = (await page.evaluate(() => navigator.clipboard.readText())).split(/\r?\n/)
    assert.equal(lines[0], '记录 3\t3')
    assert.equal(lines.at(-1), `记录 ${end.row}\t${end.row}`)
    assert.ok(await grid.locator('tr[aria-rowindex]').count() <= 96)
    await page.locator('.pane:visible .cell-address').fill('A1999')
    await page.locator('.pane:visible .cell-address').press('Enter')
    await cell(1999, 1).waitFor()
    assert.match(await cell(1999, 1).textContent(), /记录 1999/)
    console.log('通过：Excel 矩形拖选、合并单元格、编辑、连续滚动和跨视口复制')
  } finally {
    await context.close()
  }
}
