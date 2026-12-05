import { message, ui } from './locale.js'
import { element, button } from './dom.js'
import { columnName } from './text.js'
import { FormatTools, sameValue, setEntry } from './format-tools.js'
import { grouped, offsets } from './find-bar.js'
import { SheetRows, blockRows as height, maxRows } from './sheet-rows.js'

const width = 12, maxCols = 16384, windowBlocks = 3, rowHeaderWidth = 68
const blockAtRow = row => Math.floor((row - 1) / height)
const firstRow = block => block * height + 1
const cellName = (r, c) => `${columnName(c - 1)}${r}`
function address(text) {
  const match = /^\$?([a-z]{1,3})\$?([1-9]\d{0,6})$/i.exec(text.trim())
  if (!match) return
  const c = [...match[1].toUpperCase()].reduce((n, ch) => n * 26 + ch.charCodeAt(0) - 64, 0)
  const r = Number(match[2])
  if (c <= maxCols && r <= maxRows) return [r, c]
}
export class SheetView {
  sequence = 0
  memories = new Map()
  originals = new Map()
  layouts = new Map()
  windows = new Map()
  blocks = windowBlocks
  constructor(pane) {
    this.pane = pane
    this.sheet = Math.max(0, pane.info.sheets.findIndex(s => !s.hidden))
    this.r = this.c = this.left = 1
    this.dom = element('section', 'sheet-view')
    this.bar = element('div', 'cell-bar')
    this.address = element('input', 'cell-address')
    this.address.setAttribute('aria-label', '单元格地址')
    this.address.title = '输入单元格地址后按回车跳转'
    this.address.onkeydown = e => {
      if (e.key !== 'Enter' || e.isComposing) return
      const target = address(this.address.value)
      if (target) this.select(...target)
      else this.pane.error('请输入 A1 到 XFD1048576 之间的单元格地址。')
    }
    this.input = element('textarea', 'cell-input')
    this.input.rows = 1
    this.input.setAttribute('aria-label', '单元格值或公式')
    this.input.oninput = () => this.pane.notify()
    this.input.onblur = () => {
      this.caret={ sheet:this.sheet, row:this.r, col:this.c, from:this.input.selectionStart, to:this.input.selectionEnd }
    }
    this.input.onkeydown = e => {
      if (e.isComposing || e.keyCode === 229) return
      if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); this.select(this.r + 1, this.c, true) }
      else if (e.key === 'Tab') { e.preventDefault(); this.select(this.r, this.c + (e.shiftKey ? -1 : 1), true) }
      else if (e.key === 'Escape') { this.input.value = this.inputValue; this.pane.notify() }
    }
    this.apply = button('应用', () => { if (this.commit()) this.refresh() })
    this.bar.append(this.address, element('span', 'formula-label', 'ƒx'), this.input, this.apply)
    this.scroll = element('div', 'grid-scroll office-scroll')
    this.scroll.style.setProperty('--sheet-row-header', `${rowHeaderWidth}px`)
    this.scroll.tabIndex = -1
    this.scroll.onscroll = () => this.scheduleViewport()
    this.table = element('table', 'sheet-grid office-grid')
    this.table.setAttribute('role', 'grid')
    this.table.setAttribute('aria-multiselectable', 'true')
    this.table.setAttribute('aria-rowcount', String(maxRows + 1))
    this.table.setAttribute('aria-colcount', String(maxCols + 1))
    this.scroll.append(this.table)
    this.nav = element('div', 'grid-nav')
    this.tabs = element('div', 'sheet-tabs')
    this.tabs.setAttribute('aria-label', '工作表')
    pane.info.sheets.forEach((s, i) => {
      const tab = button(s.hidden ? message('{0}（隐藏）', s.name) : s.name, () => this.switchSheet(i))
      this.tabs.append(tab)
    })
    this.tools=new FormatTools(true,(key,value)=>this.format(key,value))
    this.dom.append(this.tools.dom,this.bar, this.scroll, this.nav, this.tabs)
    this.table.onclick = e => {
      const td = e.target.closest('td')
      if (td?.dataset.row && (!e.detail || e.pointerType === 'touch'))
        this.select(+td.dataset.row, +td.dataset.col, { edit: this.pane.mode === 'edit', reveal: false })
    }
    this.table.onpointerdown = e => this.startDrag(e)
    this.table.onpointermove = e => this.moveDrag(e)
    this.table.onpointerup = e => this.finishDrag(e, true)
    this.table.onpointercancel = this.table.onlostpointercapture = e => this.finishDrag(e, false)
    this.scroll.oncopy = e => this.copySelection(e)
    this.scroll.onkeydown = e => {
      const moves = { ArrowUp: [-1,0], ArrowDown: [1,0], ArrowLeft: [0,-1], ArrowRight: [0,1] }
      if (moves[e.key]) { e.preventDefault(); const [r,c] = moves[e.key]; this.select(this.r+r, this.c+c) }
      if (e.key === 'Enter' && this.pane.mode === 'edit') this.input.focus()
      if (e.key === 'Escape' && this.range) { this.range = this.selectionWindows = null; this.paintSelection() }
    }
    this.setMode()
  }
  localize() {
    this.pane.info.sheets.forEach((s, i) => {
      if (s.hidden) this.tabs.children[i].textContent = message('{0}（隐藏）', s.name)
    })
    for (const cell of this.table.querySelectorAll('[data-cached-formula]')) cell.title = message('{0}（使用文件缓存，待完整重算）', cell.dataset.cachedFormula)
    for (const cell of this.table.querySelectorAll('[data-recalculate]')) cell.textContent = ui('待重算')
  }
  get location() { return `${this.pane.info.sheets[this.sheet].name} · ${cellName(this.r, this.c)}` }
  setMode() {
    this.tools.dom.hidden=this.pane.mode!=='edit'
    this.input.readOnly = this.pane.mode !== 'edit' || !!this.group
    this.input.title = this.group ? '数组公式或数据表区域，不能单独修改此单元格' : ''
    this.apply.hidden = this.input.readOnly
  }
  format(key,value) {
    if (this.pane.mode!=='edit'||this.input.disabled) return
    this.commit()
    const sheet=this.sheet, address=cellName(this.r,this.c)
    const edits=this.pane.edits, cells=edits.cellFormats[sheet]??{}
    const first=this.baseFormats.get(`${sheet}/${address}`)??{}
    const patch=setEntry(cells[address],key,first[key]===value?undefined:value)
    const next=setEntry(cells,address,Object.keys(patch).length?patch:undefined)
    if(sameValue(next,cells))return
    this.pane.applyChanges({...edits,cellFormats:setEntry(edits.cellFormats,sheet,Object.keys(next).length?next:undefined)})
    this.refresh()
  }
  pending() { return this.inputValue !== undefined && !this.input.readOnly && this.input.value !== this.inputValue }
  commit() {
    if (!this.pending()) return false
    const key = cellName(this.r, this.c), id = `${this.sheet}/${key}`
    if (!this.originals.has(id)) this.originals.set(id, this.inputValue)
    const value = this.input.value
    this.inputValue = value
    return this.pane.change(key, this.sheet, value, this.originals.get(id))
  }
  async load() { await this.draw(this.position()) }
  destroy() {
    cancelAnimationFrame(this.scrollFrame)
    if (this.drag) cancelAnimationFrame(this.drag.frame)
    this.drag = null
  }
  refresh() {
    const position = this.hasCell(this.r, this.c) ? this.position() : { block: blockAtRow(this.r), inset: 0 }
    return this.draw(position).catch(error => this.pane.error(error))
  }
  activate() {
    const c=this.caret
    if (!c || this.pane.mode!=='edit' || c.sheet!==this.sheet || c.row!==this.r || c.col!==this.c) return
    this.input.focus({preventScroll:true})
    this.input.setSelectionRange(c.from,c.to)
  }
  editsJson() {
    if (this.cachedEditsRef !== this.pane.edits) {
      this.cachedEditsRef = this.pane.edits
      this.cachedEditsJson = JSON.stringify(this.pane.edits)
    }
    return this.cachedEditsJson
  }
  async findMatches(query,valid) {
    const groups=[]
    const edits = this.editsJson()
    for(let i=0;i<this.pane.info.sheets.length;i++){
      if(!valid())return []
      const cells=await this.pane.worker.call('find',[i,query,edits])
      for(const [row,col,positions] of cells)groups.push({sheet:i,row,col,offsets:positions})
    }
    return grouped(groups)
  }
  async showMatch(query,results,index,reveal) {
    const current=results.at(index), g=current.group
    if(reveal){
      if(this.sheet!==g.sheet) this.changeSheet(g.sheet)
      await this.select(g.row, g.col, { focus: false })
      if(this.pane.findBar.results!==results||this.pane.findBar.index!==index)return
    }
    for(const cell of this.table.querySelectorAll('td')){
      const text=cell.textContent,positions=offsets(text,query)
      if(!positions.length)continue
      cell.replaceChildren()
      let pos=0
      for(const at of positions){
        cell.append(document.createTextNode(text.slice(pos,at)))
        const selected=g.sheet===this.sheet&&+cell.dataset.row===g.row&&+cell.dataset.col===g.col&&at===current.offset
        const mark=element('mark',selected?'find-hit current':'find-hit',text.slice(at,at+query.length))
        cell.append(mark);pos=at+query.length
        if(selected&&reveal)mark.scrollIntoView({block:'nearest',inline:'nearest'})
      }
      cell.append(document.createTextNode(text.slice(pos)))
    }
  }
  clearFind(){for(const mark of this.table.querySelectorAll('mark.find-hit'))mark.replaceWith(mark.textContent)}
  cellBounds(cell) {
    const row = Math.max(+cell.dataset.row, this.rendered.top)
    const col = Math.max(+cell.dataset.col, this.rendered.left)
    return [row, col, row + cell.rowSpan - 1, col + cell.colSpan - 1]
  }
  selectionCell(cell) {
    const row = +cell.dataset.row, col = +cell.dataset.col
    const merge = this.rendered.model.merges.find(([[r, c]]) => row === r && col === c)
    return merge
      ? [row, Math.max(col, this.rendered.left), merge[1][0], Math.min(merge[1][1], this.rendered.right)]
      : [row, col, row, col]
  }
  selectionBetween(drag, b) {
    const a = drag.start
    let range = [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]
    const { left, right: bandRight } = this.rendered
    let changed
    do {
      changed = false
      const [r0, c0, r1, c1] = range
      for (const [[row, col], [bottom, right]] of drag.merges.values()) {
        if (row > r1 || col > c1 || bottom < r0 || right < c0) continue
        const expanded = [
          Math.min(range[0], row), Math.max(left, Math.min(range[1], col)),
          Math.max(range[2], bottom), Math.min(bandRight, Math.max(range[3], right)),
        ]
        if (expanded.some((edge, i) => edge !== range[i])) changed = true
        range = expanded
      }
    } while (changed)
    return range
  }
  paintSelection(range = this.range, row = this.r, col = this.c) {
    if (!this.rendered) return
    for (const cell of this.table.querySelectorAll('td[data-row]')) {
      const active = +cell.dataset.row === row && +cell.dataset.col === col
      const tabIndex = active ? 0 : -1
      if (cell.tabIndex !== tabIndex) cell.tabIndex = tabIndex
      if (!range && !active && cell.getAttribute('aria-selected') === 'false') continue
      const [r0, c0, r1, c1] = this.cellBounds(cell)
      const [top, left, bottom, right] = range ?? [r0, c0, r1, c1]
      const selected = range ? r0 <= bottom && c0 <= right && r1 >= top && c1 >= left : active
      const aria = String(selected)
      if (cell.getAttribute('aria-selected') !== aria) cell.setAttribute('aria-selected', aria)
      if (selected) {
        const edges = []
        if (r0 === top) edges.push('top')
        if (c0 === left) edges.push('left')
        if (r1 === bottom) edges.push('bottom')
        if (c1 === right) edges.push('right')
        const value = edges.join(' ')
        if (cell.dataset.selectionEdges !== value) cell.dataset.selectionEdges = value
      } else delete cell.dataset.selectionEdges
    }
  }
  startDrag(e) {
    if (!e.isPrimary || e.button !== 0 || e.pointerType === 'touch' || this.drawing) return
    const cell = e.target.closest('td[data-row]')
    if (!cell) return
    e.preventDefault()
    this.table.setPointerCapture(e.pointerId)
    const row = +cell.dataset.row, col = +cell.dataset.col
    this.drag = { id: e.pointerId, row, col, start: this.selectionCell(cell), end: cell, range: null, windows: new Map(), merges: new Map() }
    this.rememberDragWindow()
    this.paintSelection(null, row, col)
  }
  rememberDragWindow() {
    const { top, model } = this.rendered
    const { windows, merges } = this.drag
    windows.set(top, this.rendered)
    if (windows.size > 8) {
      const keys = windows.keys()
      keys.next()
      windows.delete(keys.next().value)
    }
    for (const merge of model.merges) merges.set(merge[0].join('/'), merge)
  }
  moveDrag(e) {
    const drag = this.drag
    if (drag?.id !== e.pointerId || this.drawing) return
    drag.x = e.clientX
    drag.y = e.clientY
    this.trackDrag(drag)
    if (!drag.frame) drag.frame = requestAnimationFrame(() => this.scrollDrag(drag))
  }
  trackDrag(drag) {
    const port = this.scroll.getBoundingClientRect()
    const body = this.table.tBodies[0].getBoundingClientRect()
    const header = this.table.tHead.getBoundingClientRect()
    const rowHeader = this.table.tHead.rows[0].cells[0].getBoundingClientRect()
    const left = Math.max(port.left, rowHeader.right), top = Math.max(body.top, header.bottom, port.top)
    const right = Math.min(body.right, port.left + this.scroll.clientWidth)
    const bottom = Math.min(body.bottom, port.top + this.scroll.clientHeight)
    if (right <= left || bottom <= top) return
    const cell = document.elementFromPoint(
      Math.max(left, Math.min(right - 1, drag.x)),
      Math.max(top, Math.min(bottom - 1, drag.y))
    )?.closest('td[data-row]')
    if (!cell?.dataset.row || !this.table.contains(cell) || cell === drag.end) return
    drag.end = cell
    const end = this.selectionCell(cell)
    drag.range = end.every((edge, i) => edge === drag.start[i]) ? null : this.selectionBetween(drag, end)
    this.paintSelection(drag.range, drag.row, drag.col)
  }
  scrollDrag(drag) {
    drag.frame = 0
    if (this.drag !== drag || this.drawing) return
    const { left, top } = this.scroll.getBoundingClientRect()
    const dx = drag.x - Math.max(left, Math.min(left + this.scroll.clientWidth, drag.x))
    const dy = drag.y - Math.max(top, Math.min(top + this.scroll.clientHeight, drag.y))
    if (!dx && !dy) return
    const before = [this.scroll.scrollLeft, this.scroll.scrollTop]
    this.scroll.scrollBy(Math.max(-24, Math.min(24, dx)), Math.max(-24, Math.min(24, dy)))
    if (this.scroll.scrollLeft !== before[0] || this.scroll.scrollTop !== before[1]) {
      this.trackDrag(drag)
      drag.frame = requestAnimationFrame(() => this.scrollDrag(drag))
    }
  }
  finishDrag(e, apply) {
    const drag = this.drag
    if (drag?.id !== e.pointerId) return
    this.drag = null
    cancelAnimationFrame(drag.frame)
    if (!apply || this.drawing) {
      this.paintSelection()
      return
    }
    const { range, row, col, windows } = drag
    this.select(row, col, { edit: !range && this.pane.mode === 'edit', range, reveal: false, windows: range ? windows : null })
  }
  copySelection(e) {
    if (!e.clipboardData || this.drawing || this.drag || !this.rendered) return
    e.preventDefault()
    const cell = this.table.querySelector('td[tabindex="0"]')
    if (!this.range && !cell) {
      e.clipboardData.setData('text/plain', this.clipboardValue(this.activeValue))
      return
    }
    const range = this.range ?? this.selectionCell(cell)
    const windows = this.selectionRevision === this.pane.edits ? [...(this.selectionWindows?.values() ?? [])] : []
    if (this.renderedRevision === this.pane.edits) windows.unshift(this.rendered)
    const parts = this.clipboardParts(range, windows)
    if (parts.every(part => part.view)) {
      e.clipboardData.setData('text/plain', parts.map(part => this.clipboardRows(range, part)).join('\r\n'))
    } else if (globalThis.ClipboardItem && navigator.clipboard?.write) {
      const sheet = this.sheet, band = this.left, edits = this.editsJson()
      const text = (async () => {
        const rows = []
        for (const part of parts) {
          if (!part.view) {
            const model = await this.pane.worker.call('grid', [sheet, part.top, band, part.bottom - part.top + 1, width, edits])
            part.view = { left: band, model }
          }
          rows.push(this.clipboardRows(range, part))
        }
        return new Blob([rows.join('\r\n')], { type: 'text/plain' })
      })()
      navigator.clipboard.write([new ClipboardItem({ 'text/plain': text })]).catch(error => this.pane.error(error))
    } else {
      this.pane.error('当前无法从未加载的工作表区域复制。')
    }
  }
  clipboardParts([top, , bottom], windows) {
    const parts = []
    while (top <= bottom) {
      const view = windows.find(window => window.top <= top && window.bottom >= top)
      const end = view
        ? Math.min(bottom, view.bottom)
        : Math.min(bottom, top + 127, ...windows.filter(window => window.top > top).map(window => window.top - 1))
      parts.push({ top, bottom: end, view })
      top = end + 1
    }
    return parts
  }
  clipboardRows([, left, , right], { top, bottom, view }) {
    const rows = []
    for (let row = top; row <= bottom; row++) {
      const values = []
      const merges = view.model.merges.filter(([[r], [last]]) => r <= row && row <= last)
      for (let col = left; col <= right; col++) {
        const merge = merges.find(([[, c], [, last]]) => c <= col && col <= last)
        const [r, c] = merge?.[0] ?? [row, col]
        const include = row === r && col === Math.max(left, c)
        values.push(include ? this.clipboardValue(view.model.cells[cellName(r, c)]) : '')
      }
      rows.push(values.join('\t'))
    }
    return rows.join('\r\n')
  }
  clipboardValue(value) {
    return value?.pendingRecalculation ? ui('待重算') : value?.clipboard ?? value?.display ?? ''
  }
  syncSelection(model) {
    const key = cellName(this.r, this.c)
    const v = model.cells[key] ?? {}
    this.activeValue = v
    const style = { ...v, bold: !!v.bold, italic: !!v.italic, underline: !!v.underline, number: v.numberId ?? 0, align: v.align ?? 'general', color: v.color?.slice(1).toUpperCase(), fill: v.fill?.slice(1).toUpperCase() }
    this.baseFormats ??= new Map()
    if (!this.baseFormats.has(`${this.sheet}/${key}`)) this.baseFormats.set(`${this.sheet}/${key}`, style)
    this.tools.sync(style)
    this.address.value = key
    this.input.disabled = false
    this.inputValue = this.input.value = model.cells[key]?.input ?? ''
    this.group = model.formulaGroups?.find(([[r0, c0], [r1, c1]]) => this.r >= r0 && this.r <= r1 && this.c >= c0 && this.c <= c1)
    this.setMode()
    this.pane.notify()
  }
  async select(r, c, { edit = false, focus = true, range = null, reveal = true, windows = null } = {}) {
    const committed = this.commit()
    this.r = Math.max(1, Math.min(maxRows, r)); this.c = Math.max(1, Math.min(maxCols, c))
    this.range = range
    this.selectionWindows = windows
    this.selectionRevision = committed ? null : this.pane.edits
    const nextLeft = range ? this.rendered.left : Math.floor((this.c - 1) / width) * width + 1
    const sameWindow = !committed && !this.drawing && this.hasCell(this.r, this.c) && this.left === nextLeft
    const newBand = this.left !== nextLeft
    this.left = nextLeft
    if (sameWindow) {
      const model = this.rendered.model
      for (const [[r0, c0], [r1, c1]] of model.merges) {
        if (this.r >= r0 && this.r <= r1 && this.c >= c0 && this.c <= c1) { this.r = r0; this.c = c0; break }
      }
      this.paintSelection()
      this.syncSelection(model)
    } else if (range && !committed && windows) {
      const anchor = [...windows.values()].find(view => this.inView(view, this.r, this.c))
      if (anchor) this.syncSelection(anchor.model)
      this.paintSelection()
    } else {
      const position = range || (!newBand && this.hasCell(this.r, this.c))
        ? this.position() : { block: blockAtRow(this.r), inset: 0 }
      await this.draw(position).catch(error => this.pane.error(error))
      if (newBand) this.scroll.scrollLeft = 0
    }
    if (this.pane.disposed) return
    const cell = this.table.querySelector('td[tabindex="0"]')
    if (reveal && cell) cell.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    if (edit && !this.input.readOnly) { this.input.focus(); this.input.select() }
    else if (focus) (cell ?? this.scroll).focus({ preventScroll: true })
  }
  changeSheet(index) {
    this.commit()
    this.memories.set(this.sheet, [this.r, this.c, this.position(), this.scroll.scrollLeft])
    this.sheet = index
    this.inputValue = undefined
  }
  async switchSheet(index) {
    if (index === this.sheet) return
    this.changeSheet(index)
    const [r,c,position,x] = this.memories.get(index) ?? [1,1,{block:0,inset:0},0]
    this.r = r
    this.c = c
    this.left = Math.floor((c - 1) / width) * width + 1
    this.range = this.selectionWindows = null
    try {
      await this.draw(position)
      if (this.sheet === index) this.scroll.scrollLeft = x
    } catch (error) { this.pane.error(error) }
  }
  async printTo(root) {
    this.commit()
    const edits = JSON.stringify(this.pane.edits), sheet = this.sheet
    const read = (row,col) => this.pane.worker.call('grid',[sheet,row,col,128,width,edits])
    const first = await read(1,1)
    for (let left=1; left<=Math.max(first.cols,1); left+=width) {
      const table=element('table','print-sheet')
      root.append(table)
      for (let top=1; top<=Math.max(first.rows,1); top+=128) {
        const model = top===1 && left===1 ? first : await read(top,left)
        const {body} = this.gridParts(model,top,left,Math.min(top+127,first.rows),Math.min(left+width-1,first.cols),false)
        body.querySelectorAll('.row-number').forEach(th=>th.remove())
        table.append(body)
      }
    }
  }
  gridParts(model,top,left,bottom,right,interactive,reusable) {
    const head = element('thead'), tr = element('tr'), body = element('tbody')
    tr.append(element('th'))
    let tableWidth = rowHeaderWidth
    if (interactive) tr.firstChild.style.width = `${rowHeaderWidth}px`
    for (let c = left; c <= right; c++) {
      const th = element('th', '', columnName(c - 1))
      const width = model.widths.find(([a,b]) => a <= c && b >= c)?.[2]
      if (interactive) {
        const size = Math.min(420, Math.max(95, width ? width * 7 + 5 : 95))
        th.style.width = `${size}px`
        tableWidth += size
      } else if (width) th.style.minWidth = `${Math.min(420, Math.max(32, width * 7 + 5))}px`
      tr.append(th)
    }
    head.append(tr)
    const covered = new Set(), anchors = new Map(), mergedRows = new Set()
    for (const [[r0,c0],[r1,c1]] of model.merges) {
      const firstR = Math.max(top,r0), firstC = Math.max(left,c0)
      anchors.set(cellName(firstR,firstC), { row:r0, col:c0, height:Math.min(bottom,r1)-firstR+1, width:Math.min(right,c1)-firstC+1 })
      for (let r=firstR; r<=Math.min(bottom,r1); r++) {
        mergedRows.add(r)
        for (let c=firstC; c<=Math.min(right,c1); c++) {
          if (r!==firstR || c!==firstC) covered.add(cellName(r,c))
        }
      }
      if (interactive && this.r >= r0 && this.r <= r1 && this.c >= c0 && this.c <= c1) { this.r=r0; this.c=c0 }
    }
    for (let r=top; r<=bottom; r++) {
      const existing = reusable?.get(r)
      if (existing && !mergedRows.has(r)) {
        body.append(existing)
        continue
      }
      const row=element('tr')
      if (interactive) row.setAttribute('aria-rowindex', String(r + 1))
      if (model.heights[r]) row.style.height = `${Math.min(409, model.heights[r])}pt`
      row.append(element('th','row-number',String(r)))
      for (let c=left; c<=right; c++) {
        const a=cellName(r,c)
        if (covered.has(a)) continue
        const merge=anchors.get(a), rr=merge?.row ?? r, cc=merge?.col ?? c
        const value=model.cells[cellName(rr,cc)]
        const td=element('td','',value?.display ?? '')
        if (value?.pendingRecalculation) { td.dataset.recalculate = ''; td.textContent = ui('待重算') }
        if (value?.cached && value.formula) td.dataset.cachedFormula = value.input
        td.dataset.row=rr; td.dataset.col=cc
        if (merge) { td.rowSpan=merge.height; td.colSpan=merge.width }
        if (interactive) {
          td.tabIndex = -1
          td.setAttribute('aria-colindex', String(c + 1))
        }
        if (value?.align && value.align!=='general') td.style.textAlign=value.align
        else if (value?.number) td.style.textAlign='right'
        if (value?.bold) td.style.fontWeight='bold'
        if (value?.italic) td.style.fontStyle='italic'
        if (value?.underline) td.style.textDecoration='underline'
        if (value?.font) td.style.fontFamily=`${JSON.stringify(value.font)}, sans-serif`
        if (value?.size) td.style.fontSize=`${value.size}pt`
        if (value?.color) td.style.color=value.color
        if (value?.fill) td.style.backgroundColor=value.fill
        if (value?.formula) td.title=value.cached ? message('{0}（使用文件缓存，待完整重算）', value.input) : value.input
        row.append(td)
      }
      body.append(row)
    }
    return {head,body,tableWidth}
  }
  get rowLayout() {
    const key = `${this.sheet}/${this.left}`
    if (!this.layouts.has(key)) this.layouts.set(key, new SheetRows())
    return this.layouts.get(key)
  }
  position() {
    const y = this.scroll.scrollTop
    const block = this.rowLayout.blockAt(y, this.blocks)
    return { block, inset: y - this.rowLayout.offset(block) }
  }
  inView(view, row, col) {
    return view?.sheet === this.sheet && row >= view.top && row <= view.bottom && col >= view.left && col <= view.right
  }
  hasCell(row, col) { return this.inView(this.rendered, row, col) }
  readWindow(sheet, top, left, count) {
    if (this.windowsRevision !== this.pane.edits) {
      this.windowsRevision = this.pane.edits
      this.windows.clear()
    }
    const key = `${sheet}/${top}/${left}/${count}`
    const cached = this.windows.get(key)
    if (cached) {
      this.windows.delete(key)
      this.windows.set(key, cached)
      return cached
    }
    const request = this.pane.worker.call('grid', [sheet, top, left, count, width, this.editsJson()])
    this.windows.set(key, request)
    if (this.windows.size > 5) this.windows.delete(this.windows.keys().next().value)
    request.catch(() => { if (this.windows.get(key) === request) this.windows.delete(key) })
    return request
  }
  scheduleViewport() {
    if (this.scrollFrame || this.pane.disposed) return
    this.scrollFrame = requestAnimationFrame(async () => {
      this.scrollFrame = 0
      if (this.drawing || this.scrolling || this.pane.disposed || !this.scroll.clientHeight || !this.rendered) return
      const position = this.position()
      if (this.navBlock !== position.block) this.updateNav(position.block, this.rendered.model)
      const edge = this.rowLayout.blockAt(this.scroll.scrollTop + this.scroll.clientHeight, this.blocks)
      if (position.block > blockAtRow(this.rendered.top) && edge < blockAtRow(this.rendered.bottom)) return
      const start = Math.max(0, position.block - 1)
      if (firstRow(start) === this.rendered.top && this.rendered.bottom >= Math.min(this.blocks, start + windowBlocks) * height) return
      this.scrolling = true
      try {
        await this.draw(position, true)
      } catch (error) { this.pane.error(error) }
      finally {
        this.scrolling = false
        if (this.position().block !== position.block) this.scheduleViewport()
      }
    })
  }
  spacer(body, pixels, before) {
    if (pixels <= 0) return
    const row = element('tr', 'sheet-spacer')
    row.setAttribute('aria-hidden', 'true')
    const cell = element('td')
    cell.colSpan = 1 + Math.min(width, maxCols - this.left + 1)
    cell.style.height = `${pixels}px`
    row.append(cell)
    if (before) body.prepend(row)
    else body.append(row)
  }
  async draw(position, scrolling = false) {
    const seq = ++this.sequence
    if (!scrolling) {
      this.drawing = true
      this.inputValue = undefined
      this.input.disabled = true
      for (const c of this.tools.controls.values()) c.disabled=true
    }
    const { sheet, left } = this, revision = this.pane.edits
    const start = Math.max(0, position.block - 1)
    const count = this.rendered ? windowBlocks : 1
    const end = Math.min(scrolling ? this.blocks : maxRows / height, start + count)
    const top = firstRow(start), bottom = end * height, right = Math.min(maxCols, left + width - 1)
    let model
    try {
      model = await this.readWindow(sheet, top, left, bottom - top + 1)
    } finally {
      if (seq === this.sequence) this.drawing = false
    }
    if (seq !== this.sequence || this.pane.disposed) return
    if (scrolling) {
      position = this.position()
      if (position.block < start || position.block >= end) return
    }
    const hadFocus = this.scroll.contains(document.activeElement)
    const reuse = this.rendered?.sheet === sheet && this.rendered.left === left && this.renderedRevision === revision
      ? new Map([...this.table.tBodies[0].rows].filter(row => row.hasAttribute('aria-rowindex'))
        .map(row => [+row.getAttribute('aria-rowindex') - 1, row]))
      : null
    const {head,body,tableWidth} = this.gridParts(model,top,left,bottom,right,true,reuse)
    this.table.style.width = `${tableWidth}px`
    this.table.replaceChildren(head,body)
    this.rendered = { sheet, top, bottom, left, right, model }
    this.renderedRevision = revision
    const layout = this.rowLayout
    for (let i = 0; i < end - start; i++) {
      const first = body.rows[i * height].getBoundingClientRect()
      const last = body.rows[(i + 1) * height - 1].getBoundingClientRect()
      const pixels = last.bottom - first.top
      if (pixels > 0) layout.measure(start + i, pixels)
    }
    this.blocks = Math.min(maxRows / height, Math.max(end, windowBlocks, blockAtRow(model.rows) + 2, blockAtRow(this.r) + 2))
    this.spacer(body, layout.offset(start), true)
    this.spacer(body, layout.offset(this.blocks) - layout.offset(end), false)
    this.scroll.scrollTop = layout.offset(position.block) + Math.min(position.inset, layout.height(position.block) - 1)
    if (this.drag) {
      this.rememberDragWindow()
      if (this.drag.x !== undefined) this.trackDrag(this.drag)
      this.paintSelection(this.drag.range, this.drag.row, this.drag.col)
    } else this.paintSelection()
    if (hadFocus) (this.table.querySelector('td[tabindex="0"]') ?? this.scroll).focus({ preventScroll: true })
    this.updateNav(position.block, model)
    if (!scrolling) {
      for (let i=0;i<this.tabs.children.length;i++) this.tabs.children[i].setAttribute('aria-pressed', String(i===sheet))
      if (this.hasCell(this.r, this.c) || model.cells[cellName(this.r, this.c)]) this.syncSelection(model)
      else {
        const origin = await this.readWindow(sheet, this.r, this.left, 1)
        if (seq === this.sequence && !this.pane.disposed) this.syncSelection(origin)
      }
    }
    this.pane.findBar?.show()
  }
  updateNav(block, model) {
    this.navBlock = block
    const { left, right } = this.rendered
    this.nav.replaceChildren(element('span','',`已用区域至 ${cellName(model.rows,model.cols)}`))
    const row = firstRow(block)
    for (const [text, ok, target] of [
      ['上一页',row>1,()=>[row-height,this.c]], ['下一页',row+height<=maxRows,()=>[row+height,this.c]],
      ['向左翻列',left>1,()=>[this.r,left-width]], ['向右翻列',right<maxCols,()=>[this.r,left+width]],
    ]) {
      const control=button(text,()=>this.select(...target())); control.disabled=!ok; this.nav.append(control)
    }
  }
}
