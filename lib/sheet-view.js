import { message, ui } from './locale.js'
import { element, button } from './dom.js'
import { columnName } from './text.js'
import { FormatTools, sameValue, setEntry } from './format-tools.js'
import { grouped, offsets } from './find-bar.js'

const height = 32, width = 12
const cellName = (r, c) => `${columnName(c - 1)}${r}`
function address(text) {
  const match = /^\$?([a-z]{1,3})\$?([1-9]\d{0,6})$/i.exec(text.trim())
  if (!match) return
  const c = [...match[1].toUpperCase()].reduce((n, ch) => n * 26 + ch.charCodeAt(0) - 64, 0)
  const r = Number(match[2])
  if (c <= 16384 && r <= 1048576) return [r, c]
}
export class SheetView {
  sequence = 0
  memories = new Map()
  originals = new Map()
  constructor(pane) {
    this.pane = pane
    this.sheet = Math.max(0, pane.info.sheets.findIndex(s => !s.hidden))
    this.r = this.c = this.top = this.left = 1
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
    this.scroll = element('div', 'grid-scroll')
    this.table = element('table', 'sheet-grid')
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
      if (td) this.select(+td.dataset.row, +td.dataset.col, this.pane.mode === 'edit')
    }
    this.table.onkeydown = e => {
      const moves = { ArrowUp: [-1,0], ArrowDown: [1,0], ArrowLeft: [0,-1], ArrowRight: [0,1] }
      if (moves[e.key]) { e.preventDefault(); const [r,c] = moves[e.key]; this.select(this.r+r, this.c+c) }
      if (e.key === 'Enter' && this.pane.mode === 'edit') this.input.focus()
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
  async load() { await this.draw() }
  refresh() { return this.draw().catch(error => this.pane.error(error)) }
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
      this.commit()
      if(this.sheet!==g.sheet)this.memories.set(this.sheet,[this.r,this.c,this.scroll.scrollTop,this.scroll.scrollLeft])
      this.sheet=g.sheet;this.r=g.row;this.c=g.col
      this.top=Math.floor((g.row-1)/height)*height+1;this.left=Math.floor((g.col-1)/width)*width+1
      await this.refresh()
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
  syncSelection(model) {
    const key = cellName(this.r, this.c)
    const v = model.cells[key] ?? {}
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
  async select(r, c, focus = false) {
    const committed = this.commit()
    this.r = Math.max(1, Math.min(1048576, r)); this.c = Math.max(1, Math.min(16384, c))
    const nextTop = Math.floor((this.r - 1) / height) * height + 1
    const nextLeft = Math.floor((this.c - 1) / width) * width + 1
    const sameWindow = !committed && !this.drawing && this.rendered && this.rendered.sheet === this.sheet && this.rendered.top === nextTop && this.rendered.left === nextLeft
    this.top = nextTop
    this.left = nextLeft
    if (sameWindow) {
      const model = this.rendered.model
      for (const [[r0, c0], [r1, c1]] of model.merges) {
        if (this.r >= r0 && this.r <= r1 && this.c >= c0 && this.c <= c1) { this.r = r0; this.c = c0; break }
      }
      const prev = this.table.querySelector('td[aria-selected="true"]')
      if (prev) { prev.setAttribute('aria-selected', 'false'); prev.tabIndex = -1 }
      const curr = this.table.querySelector(`td[data-row="${this.r}"][data-col="${this.c}"]`)
      if (curr) { curr.setAttribute('aria-selected', 'true'); curr.tabIndex = 0 }
      this.syncSelection(model)
    } else {
      await this.refresh()
    }
    if (this.pane.disposed) return
    if (focus && !this.input.readOnly) { this.input.focus(); this.input.select() }
    else this.table.querySelector('[aria-selected=\"true\"]')?.focus({ preventScroll: true })
  }
  switchSheet(index) {
    if (index === this.sheet) return
    this.commit()
    this.memories.set(this.sheet, [this.r, this.c, this.scroll.scrollTop, this.scroll.scrollLeft])
    this.sheet = index
    const [r,c,y,x] = this.memories.get(index) ?? [1,1,0,0]
    this.select(r,c).then(() => { if (this.sheet === index) this.scroll.scrollTo(x,y) })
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
  gridParts(model,top,left,bottom,right,interactive) {
    const head = element('thead'), tr = element('tr'), body = element('tbody')
    tr.append(element('th'))
    for (let c = left; c <= right; c++) {
      const th = element('th', '', columnName(c - 1))
      const width = model.widths.find(([a,b]) => a <= c && b >= c)?.[2]
      if (width) th.style.minWidth = `${Math.min(420, Math.max(32, width * 7 + 5))}px`
      tr.append(th)
    }
    head.append(tr)
    const covered = new Set(), anchors = new Map()
    for (const [[r0,c0],[r1,c1]] of model.merges) {
      const firstR = Math.max(top,r0), firstC = Math.max(left,c0)
      anchors.set(cellName(firstR,firstC), { row:r0, col:c0, height:Math.min(bottom,r1)-firstR+1, width:Math.min(right,c1)-firstC+1 })
      for (let r=firstR; r<=Math.min(bottom,r1); r++) for (let c=firstC; c<=Math.min(right,c1); c++) {
        if (r!==firstR || c!==firstC) covered.add(cellName(r,c))
      }
      if (interactive && this.r >= r0 && this.r <= r1 && this.c >= c0 && this.c <= c1) { this.r=r0; this.c=c0 }
    }
    for (let r=top; r<=bottom; r++) {
      const row=element('tr')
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
        if (interactive) td.setAttribute('aria-selected',String(rr===this.r && cc===this.c))
        td.tabIndex=rr===this.r && cc===this.c ? 0 : -1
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
    return {head,body}
  }
  async draw() {
    const seq = ++this.sequence
    this.drawing = true
    this.inputValue = undefined
    this.input.disabled = true
    for (const c of this.tools.controls.values()) c.disabled=true
    const { sheet, top, left } = this
    let model
    try {
      model = await this.pane.worker.call('grid', [sheet, top, left, height, width, this.editsJson()])
    } finally {
      if (seq === this.sequence) this.drawing = false
    }
    if (seq !== this.sequence || this.pane.disposed) return
    const bottom = Math.min(1048576, top + height - 1), right = Math.min(16384, left + width - 1)
    const {head,body} = this.gridParts(model,top,left,bottom,right,true)
    this.table.replaceChildren(head,body)
    this.rendered = { sheet, top, left, model }
    this.nav.replaceChildren(element('span','',`已用区域至 ${cellName(model.rows,model.cols)}`))
    for (const [text, ok, r, c] of [
      ['上一页',top>1,top-height,this.c], ['下一页',bottom<1048576,top+height,this.c],
      ['向左翻列',left>1,this.r,left-width], ['向右翻列',right<16384,this.r,left+width],
    ]) {
      const control=button(text,()=>this.select(r,c)); control.disabled=!ok; this.nav.append(control)
    }
    for (let i=0;i<this.tabs.children.length;i++) this.tabs.children[i].setAttribute('aria-pressed', String(i===sheet))
    this.syncSelection(model)
    this.pane.findBar?.show()
  }
}
