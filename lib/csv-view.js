import { parseCsv } from './csv.js'
import { columnName } from './text.js'
import { element, button } from './dom.js'

const rowCount = 60, columnCount = 24

export function csvView(root, doc, selection, apply, history, showSource, firstRow = 1, delimiter = ',') {
  root.replaceChildren()
  let data
  try { data = parseCsv(doc.toString(), delimiter) } catch (error) {
    const notice = element('div', 'notice')
    notice.append(element('strong', '', 'CSV 无法显示为表格'), element('p', '', error.message), button('编辑源码', showSource))
    root.append(notice)
    return
  }
  let r = Math.min(selection.row ?? 0, data.rowCount - 1)
  let c = Math.min(selection.col ?? 0, data.columns - 1)
  const bar = element('div', 'cell-bar')
  const address = element('label', 'cell-address')
  const input = element('textarea', 'cell-input')
  input.rows = 1
  input.setAttribute('aria-label', '单元格内容')
  const submit = button('应用', () => commit())
  bar.append(address, input, submit)
  const scroll = element('div', 'grid-scroll')
  const table = element('table', 'sheet-grid')
  const nav = element('div', 'grid-nav')
  scroll.append(table)
  root.append(bar, scroll, nav)

  let draftUndone = false, renderedRow = -1, renderedCol = -1, activeCell
  const pending = () => input.value !== data.value(r, c)
  function commit() {
    if (!input.isConnected) return false
    const change = data.change(r, c, input.value)
    if (!change) return false
    apply(change)
    return true
  }
  function choose(row, col, focus = false) {
    const nextRow = Math.max(0, Math.min(row, data.rowCount - 1))
    const nextCol = Math.max(0, Math.min(col, data.columns - 1))
    selection.row = nextRow
    selection.col = nextCol
    if (commit()) {
      if (focus) root.querySelector('.cell-input')?.focus()
      return
    }
    r = nextRow
    c = nextCol
    draw()
    if (focus) input.focus()
    else activeCell.focus({ preventScroll: true })
  }
  function markActive() {
    const cell = table.tBodies[0].rows[r - renderedRow].cells[c - renderedCol + 1]
    if (cell === activeCell) return
    if (activeCell) {
      activeCell.tabIndex = -1
      activeCell.setAttribute('aria-selected', 'false')
    }
    activeCell = cell
    activeCell.tabIndex = 0
    activeCell.setAttribute('aria-selected', 'true')
  }
  function draw() {
    draftUndone = false
    address.textContent = `${columnName(c)}${r + firstRow}`
    input.value = data.value(r, c)
    const r0 = Math.floor(r / rowCount) * rowCount, c0 = Math.floor(c / columnCount) * columnCount
    if (r0 === renderedRow && c0 === renderedCol) {
      markActive()
      return
    }
    const r1 = Math.min(r0 + rowCount, data.rowCount), c1 = Math.min(c0 + columnCount, data.columns)
    const head = element('thead'), header = element('tr'), body = element('tbody')
    header.append(element('th'))
    for (let j = c0; j < c1; j++) header.append(element('th', '', columnName(j)))
    head.append(header)
    for (let i = r0; i < r1; i++) {
      const tr = element('tr')
      tr.append(element('th', 'row-number', String(i + firstRow)))
      for (let j = c0; j < c1; j++) {
        const td = element('td', '', data.value(i, j))
        td.dataset.row = i
        td.dataset.col = j
        td.tabIndex = -1
        td.setAttribute('aria-selected', 'false')
        tr.append(td)
      }
      body.append(tr)
    }
    table.replaceChildren(head, body)
    renderedRow = r0
    renderedCol = c0
    activeCell = null
    markActive()
    nav.replaceChildren(element('span', '', `${firstRow > 1 ? `第 ${firstRow}–${firstRow + data.rowCount - 1} 行` : `${data.rowCount} 行`} × ${data.columns} 列`))
    for (const [label, allowed, action] of [
      ['上一页', r0 > 0, () => choose(r0 - rowCount, c)],
      ['下一页', r1 < data.rowCount, () => choose(r1, c)],
      ['向左翻列', c0 > 0, () => choose(r, c0 - columnCount)],
      ['向右翻列', c1 < data.columns, () => choose(r, c1)],
    ]) if (allowed) nav.append(button(label, action))
  }
  table.onclick = event => {
    const td = event.target.closest('td')
    if (td) choose(+td.dataset.row, +td.dataset.col, true)
  }
  table.onkeydown = event => {
    const move = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowRight: [0, 1], ArrowLeft: [0, -1] }[event.key]
    if (move) { event.preventDefault(); choose(r + move[0], c + move[1]) }
    else if (event.key === 'Enter') { event.preventDefault(); input.focus() }
  }
  input.addEventListener('input', event => { draftUndone = event.inputType === 'historyUndo' })
  input.onkeydown = event => {
    if (event.isComposing || event.keyCode === 229) return
    const key = event.key.toLowerCase()
    if ((event.ctrlKey || event.metaKey) && !event.altKey && (key === 'z' || key === 'y')) {
      const undo = key === 'z' && !event.shiftKey
      // Keep the textarea's native typing history until its draft is back at the saved cell value.
      if (pending() || (!undo && draftUndone)) return
      event.preventDefault()
      history(undo)
      return
    }
    if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); choose(r + 1, c, true) }
    else if (event.key === 'Tab') { event.preventDefault(); choose(r, c + (event.shiftKey ? -1 : 1), true) }
    else if (event.key === 'Escape') { input.value = data.value(r, c); activeCell.focus() }
  }
  draw()
  return {
    commit, input, data, doc, firstRow, pending,
    reveal(row, col) {
      selection.row = r = Math.min(row, data.rowCount - 1)
      selection.col = c = Math.min(col, data.columns - 1)
      draw()
    },
  }
}
