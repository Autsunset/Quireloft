import { element } from './preview.js'
import { WordView } from './word-view.js'
import { SheetView } from './sheet-view.js'
import { invoke, Resource } from '@tauri-apps/api/core'
import { browserSource, desktop } from './files.js'
import { PublicationView } from './publication-view.js'
import { DocumentWorker } from './document-worker.js'
import { editRanges, sameValue, setEntry } from './format-tools.js'

class NativeOffice {
  async open(source, extension) {
    const [rid, info] = await invoke('office_open', { source:source.rid, extension })
    this.resource = new Resource(rid)
    if (this.closed) { await this.resource.close(); throw Error('文档已关闭。') }
    return JSON.parse(info)
  }
  async call(action, args) {
    const rid = this.resource.rid
    if (action === 'image') return new Uint8Array(await invoke('office_image', {rid,id:args[0]}))
    if (action === 'blocks') return JSON.parse(await invoke('office_blocks', {rid,start:args[0],count:args[1]}))
    if (action === 'find') return JSON.parse(await invoke('office_find', {rid,index:args[0],query:args[1],changes:args[2]}))
    const [index,row,col,rows,cols,changes] = args
    return JSON.parse(await invoke('office_grid', {rid,index,origin:[row,col],extent:[rows,cols],changes}))
  }
  async part(changes) { return { office:this.resource.rid, changes } }
  close() { this.closed=true; this.resource?.close().catch(()=>{}) }
}

class OfficeWorker extends DocumentWorker {
  constructor() {
    super(new Worker(new URL('./office-worker.js', import.meta.url), { type: 'module' }), 'Office')
  }
  part(changes) { return this.call('save', [changes]) }
}

export class OfficePane {
  mode = 'read'
  edits = { word: {}, sheets: {}, wordFormats: {}, paragraphs: {}, cellFormats: {} }
  saved = this.edits
  undo = []
  redo = []
  options = [['edit', '编辑'], ['read', '阅读']]

  constructor(tab, notify) {
    this.tab = tab
    this.notify = notify
    this.worker = desktop && tab.source.rid !== undefined ? new NativeOffice() : new OfficeWorker()
    this.dom = element('div', 'office-pane')
    this.dom.append(element('p', 'notice', '正在打开本地 Office 文档…'))
  }
  static async open(tab, notify, ready) {
    const pane = new OfficePane(tab, notify)
    ready(pane)
    const info = await pane.worker.open(tab.source, tab.sourceExtension || tab.ext)
    if (pane.disposed) return
    pane.info = info
    if (info.embeddedPdf) {
      const bytes = await pane.worker.call('image', [info.embeddedPdf])
      if (pane.disposed) return
      const { PdfPane } = await import('./pdf-pane.js')
      const source = browserSource(new File([bytes], tab.name, { type: 'application/pdf' }))
      return PdfPane.open({ ...tab, source }, notify, ready)
    }
    if (info.legacy || (tab.sourceExtension && tab.sourceExtension !== tab.ext)) {
      pane.exportExtension = info.kind === 'word' ? 'docx' : 'xlsx'
      tab.message = `已导入 ${tab.ext.toUpperCase()}，可另存为 ${pane.exportExtension.toUpperCase()}`
    }
    if (info.kind === 'publication') { pane.options = []; pane.surface = new PublicationView(pane) }
    else pane.surface = info.kind === 'word' ? new WordView(pane) : new SheetView(pane)
    pane.dom.replaceChildren(pane.surface.dom)
    await pane.surface.load()
    if (!pane.disposed) { pane.loaded = true; pane.findBar?.invalidate(); notify() }
  }
  data(key, sheet, source = this.edits) { return sheet === null ? source.word[key] : source.sheets[sheet]?.[key] }
  applyChanges(next) {
    this.undo.push(this.edits)
    this.redo.length=0
    this.edits=next
    this.findBar?.invalidate()
    this.tab.message=''
    this.notify()
  }
  change(key, sheet, text, original) {
    const before = this.data(key, sheet)
    const value = text === original ? undefined : text
    if (before === value) return false
    const next={...this.edits}
    if (sheet === null) {
      next.word=setEntry(next.word,key,value)
      if (next.wordFormats[key]) {
        const ranges=editRanges(next.wordFormats[key],before??original,text)
        next.wordFormats=setEntry(next.wordFormats,key,ranges.length?ranges:undefined)
      }
    } else {
      const cells=setEntry(next.sheets[sheet],key,value)
      next.sheets=setEntry(next.sheets,sheet,Object.keys(cells).length?cells:undefined)
    }
    this.applyChanges(next)
    return true
  }
  history(back) {
    this.flush()
    const from = back ? this.undo : this.redo, to = back ? this.redo : this.undo
    if (!from.length) return
    to.push(this.edits)
    this.edits=from.pop()
    this.findBar?.invalidate()
    this.notify()
    this.surface.refresh()
  }
  setMode(mode) {
    this.flush()
    this.mode = mode
    this.surface?.setMode()
    this.notify()
  }
  flush() { if (this.surface?.commit?.()) this.surface.refresh() }
  applyPreferences(key) { if (key === 'language') this.surface?.localize?.() }
  activate() { this.surface?.activate?.() }
  findMatches(query,valid){this.surface?.commit?.();return this.surface?.findMatches(query,valid)??[]}
  showMatch(...args){return this.surface?.showMatch(...args)}
  clearFind(){this.surface?.clearFind?.()}
  get dirty() { return !!this.recovered || !sameValue(this.edits,this.saved) || !!this.surface?.pending?.() }
  get canSave() { return !!this.loaded && this.info.kind !== 'publication' }
  get details() { return this.info?.label ?? (this.info?.kind === 'word' ? 'Word 文档' : this.info ? 'Excel 工作簿' : '') }
  get strategy() { return this.info?.legacy ? '旧格式导入' : '' }
  get location() { return this.surface?.location || '' }
  error(error) {
    if (!this.disposed) { this.tab.message = String(error.message ?? error); this.notify() }
  }
  async snapshot() {
    this.flush()
    const snapshot = this.edits
    const part = await this.worker.part(JSON.stringify(snapshot))
    return { parts: [part], saved: () => { this.saved=snapshot; this.recovered=false } }
  }
  destroy() { this.disposed = true; this.surface?.destroy?.(); this.worker.close() }
}
