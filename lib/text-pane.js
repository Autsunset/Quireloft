import { basicSetup, minimalSetup, EditorView } from 'codemirror'
import { Compartment, EditorState, Text } from '@codemirror/state'
import { lineNumbers } from '@codemirror/view'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { tags } from '@lezer/highlight'
import { changeFind, editorFind } from './editor-find.js'
import { grouped, offsets, scrollToRange, textRange } from './find-bar.js'
import { isolateHistory, undo, redo } from '@codemirror/commands'
import { codeExtensions, markdownExtensions, tableExtensions, encodeDoc } from './text.js'
import { languageId } from './languages.js'
import { legacyEncoder } from './files.js'
import { LargeFile } from './large-file.js'
import { button, element } from './dom.js'
import { csvBoundaries, csvDelimiter, prepareCsv } from './csv.js'
import { preferences } from './settings.js'

const access = new Compartment(), numbering = new Compartment(), editorLayout = new Compartment(), syntax = new Compartment(), themeStyle = new Compartment()
const darkHighlight = syntaxHighlighting(HighlightStyle.define([
  { tag: [tags.keyword, tags.operatorKeyword, tags.modifier], color: '#c2b5ff' },
  { tag: [tags.string, tags.special(tags.string), tags.regexp], color: '#8cd9b3' },
  { tag: [tags.number, tags.bool, tags.null, tags.atom], color: '#f0b37e' },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: '#8b8e84', fontStyle: 'italic' },
  { tag: [tags.function(tags.variableName), tags.labelName], color: '#82c0fa' },
  { tag: [tags.typeName, tags.className, tags.tagName, tags.namespace], color: '#f2a2b8' },
  { tag: [tags.propertyName, tags.attributeName], color: '#d8ccff' },
  { tag: [tags.heading, tags.strong], color: '#f1f0ec', fontWeight: '650' },
  { tag: tags.emphasis, fontStyle: 'italic' },
  { tag: [tags.link, tags.url], color: '#82c0fa', textDecoration: 'underline' },
  { tag: tags.invalid, color: '#f48582' },
]))
const themeExtension = () => document.documentElement.dataset.theme === 'dark' ? darkHighlight : []
const syntaxCache = new Map()
let jsonPreviewFn, jsonPreviewLoading, csvViewFn, csvViewLoading
function syntaxKey(ext, language) {
  if (ext === 'json') return 'json'
  if (codeExtensions.has(ext)) return 'cpp'
  return language ? `lang:${language}` : ''
}
function loadSyntax(key, language) {
  if (!key) return null
  if (syntaxCache.has(key)) return syntaxCache.get(key)
  const task = (
    key === 'json' ? import('@codemirror/lang-json').then(m => m.json()) :
    key === 'cpp' ? import('@codemirror/lang-cpp').then(m => m.cpp()) :
    import('./source-language.js').then(m => m.sourceLanguage(language))
  ).then(ext => { syntaxCache.set(key, ext); return ext })
  syntaxCache.set(key, task)
  return task
}
const layoutOptions = () => [EditorState.tabSize.of(Number(preferences.tabSize)), preferences.wrap ? EditorView.lineWrapping : []]
const modes = { edit: '编辑', read: '阅读', split: '分栏', tree: '结构', table: '表格' }
const docText = text => Text.of(text.split(/\r\n?|\n/))
const readOnly = yes => [EditorState.readOnly.of(yes), EditorView.editable.of(!yes)]

export class TextPane {
  static prepare(extension) {
    return tableExtensions.has(extension) ? prepareCsv() : undefined
  }

  selection = {}
  states = new Map()
  deltas = new Map()
  csvChanges = new Map()
  outlineOpen = preferences.outline
  revision = 0
  pageToken = 0
  headings = 0
  disposed = false

  constructor(tab, { text, format, paged, mode }, notify) {
    this.tab = tab
    this.notify = notify
    this.ext = tab.ext
    this.language = languageId(tab.name, text?.slice(0, 180).split('\n')[0])
    this.diagram = ['mmd', 'mermaid'].includes(this.ext)
    this.visual = this.language === 'svg' || this.language === 'latex' || this.diagram
    this.markdown = !paged && markdownExtensions.has(this.ext)
    this.table = tableExtensions.has(this.ext)
    this.delimiter = this.ext === 'csv' ? undefined : '\t'
    this.lightSetup = paged || (tab.source?.size ?? 0) >= 2 * 1024 ** 2
    this.format = this.savedFormat = format ?? { ending: '\n', encoding: 'utf-8', mixed: false }
    if (this.format.mixed) this.originalText = text
    this.mode = mode ?? (paged || this.visual ? 'read' : this.table ? 'table' : markdownExtensions.has(this.ext) ? preferences.mdMode : 'edit')
    this.dom = element('div', 'text-pane')
    this.layout = element('div', 'text-layout')
    this.outline = element('aside', 'outline')
    this.editor = element('section', 'source-editor')
    this.editor.setAttribute('aria-label', '文档编辑区')
    this.article = element('article', 'prose')
    this.structured = element('section', 'structured')
    this.article.onclick = e => { if (e.target.closest('a')) e.preventDefault() }
    this.layout.append(this.outline, this.editor, this.article, this.structured)
    this.dom.append(this.layout)
    if (paged) {
      this.large = new LargeFile(tab.source, () => this.indexUpdated(), this.table, this.format.encoding)
      this.makePager()
      this.dom.prepend(this.pager)
      this.editor.addEventListener('wheel', e => this.wheel(e), { passive: false })
    } else {
      this.baseline = docText(text)
      if (!this.markdown) this.makeView(this.baseline)
    }
    if (this.markdown) {
      this.article.onscroll = () => { if (this.article.clientHeight) this.readTop = this.article.scrollTop }
    }
    this.render()
  }

  get documentText() { return this.view?.state.doc ?? this.parkedState?.doc ?? this.baseline }

  parkEditor() {
    if (!this.view) return
    this.parkedState = this.view.state
    if (this.view.scrollDOM.clientHeight) this.editScroll = [this.view.scrollDOM.scrollLeft, this.view.scrollDOM.scrollTop]
    this.view.destroy()
    this.view = null
  }

  dropPreview() {
    if (!this.markdownDoc) return
    if (this.article.clientHeight) this.readTop = this.article.scrollTop
    this.markdownDoc = null
    this.article.replaceChildren()
    this.outline.replaceChildren()
  }

  setVisible(visible) {
    if (!this.markdown || this.visible === visible) return
    this.visible = visible
    clearTimeout(this.parkTimer)
    if (visible) {
      if (this.parked) { this.parked = false; this.render(); this.findBar?.invalidate() }
      return
    }
    const park = () => {
      if (this.visible || this.disposed) return
      if (this.view?.composing) { this.parkTimer = setTimeout(park, 500); return }
      this.parked = true
      clearTimeout(this.renderTimer)
      this.findBar?.releaseResults()
      this.parkEditor()
      this.dropPreview()
    }
    this.parkTimer = setTimeout(park, 750)
  }

  loadMarkdown() {
    this.markdownLoading ??= import('./markdown-preview.js').then(({ markdownPreview }) => {
      this.previewMarkdown = markdownPreview
      if (!this.disposed && !this.parked) { this.render(); this.findBar?.invalidate(); this.notify() }
    }).catch(error => {
      this.markdownLoading = null
      if (!this.disposed) { this.tab.message = String(error); this.notify() }
    })
  }

  get options() {
    const ids = ['edit', 'read']
    if (!this.large) {
      if (markdownExtensions.has(this.ext) || this.visual) ids.push('split')
      if (this.ext === 'json') ids.push('tree')
    }
    if (this.table) ids.push('table')
    return ids.map(id => [id, modes[id]])
  }

  makeView(doc, cached) {
    const firstLine = this.large ? this.firstLine(this.large.page) : 1
    const numbers = lineNumbers({ formatNumber: n => String(n + firstLine - 1) })
    const key = this.large ? '' : syntaxKey(this.ext, this.language)
    const loaded = loadSyntax(key, this.language)
    const initialSyntax = loaded && typeof loaded.then !== 'function' ? loaded : []
    const state = cached ?? EditorState.create({ doc, extensions: [
      editorFind, numbering.of(numbers), this.lightSetup ? minimalSetup : basicSetup, access.of(readOnly(false)), editorLayout.of(layoutOptions()),
      syntax.of(initialSyntax), themeStyle.of(themeExtension()),
      EditorView.contentAttributes.of({ 'aria-label': '文档正文', spellcheck: 'false' }),
      EditorView.updateListener.of(update => {
        if (update.docChanged) {
          this.revision++
          this.tab.message = ''
          queueMicrotask(()=>{if(!this.disposed)this.findBar?.invalidate()})
          if (this.large) {
            this.large.change(this.large.page, update.state.doc, this.original)
            const delta = update.state.doc.lines - this.original.lines
            if (delta) this.deltas.set(this.large.page, delta)
            else this.deltas.delete(this.large.page)
            if (this.table) this.updateCsvBoundary(update.state.doc)
          }
          if (this.mode === 'split') {
            clearTimeout(this.renderTimer)
            this.renderTimer = setTimeout(() => this.render(), 140)
          }
        }
        if (update.docChanged || update.selectionSet) this.notify()
      }),
    ] })
    if (this.view) this.view.setState(state)
    else this.view = new EditorView({ state, parent: this.editor })
    if (cached) this.view.dispatch({ effects: [numbering.reconfigure(numbers), editorLayout.reconfigure(layoutOptions()), themeStyle.reconfigure(themeExtension())] })
    if (!cached && loaded && typeof loaded.then === 'function') {
      loaded.then(ext => {
        if (!this.disposed && this.view) this.view.dispatch({ effects: syntax.reconfigure(ext) })
      }).catch(() => {})
    }
  }

  applyPreferences(key) {
    if (key === 'outline') { this.outlineOpen = preferences.outline; this.render() }
    if (['wrap','tabSize'].includes(key)) this.view?.dispatch({ effects: editorLayout.reconfigure(layoutOptions()) })
    if (key === 'theme') this.view?.dispatch({ effects: themeStyle.reconfigure(themeExtension()) })
    if (['fontSize','lineNumbers'].includes(key)) this.view?.requestMeasure()
  }

  firstLine(index) {
    let line = this.large.pages[index].firstLine
    for (const [page, delta] of this.deltas) if (page < index) line += delta
    return line
  }

  updateCsvBoundary(doc) {
    const { page, pages, patches } = this.large
    if (!patches.has(page)) { this.csvChanges.delete(page); return }
    const original = this.csvChanges.get(page)?.original ?? csvBoundaries(this.original.toString(), pages[page].quotedAtStart)
    const changed = csvBoundaries(doc.toString(), pages[page].quotedAtStart)
    this.csvChanges.set(page, { original, changed })
  }

  csvWindow() {
    if (!this.large) return { first:1, complete:true }
    const { pages, page, done } = this.large
    const meta = pages[page]
    let first = meta.firstRecord, balanced = true
    for (const [i,{original,changed}] of this.csvChanges) {
      if (i >= page) continue
      first += changed.records - original.records
      if (changed.quoted !== original.quoted) balanced = !balanced
    }
    const previous = this.csvChanges.get(page-1)?.changed
    const current = this.csvChanges.get(page)?.changed
    const starts = page === 0 || (previous?.endsRecord ?? meta.recordStart)
    const ends = current ? (!current.quoted && ((done && page===pages.length-1) || current.endsRecord)) : meta.recordEnd
    return { first, complete:balanced && starts && ends }
  }

  makePager() {
    this.pager = element('div', 'page-bar')
    this.prev = button('‹', () => this.goPage(this.large.page - 1), '上一块')
    this.next = button('›', () => this.goPage(this.large.page + 1), '下一块')
    this.prev.setAttribute('aria-label', '上一块')
    this.next.setAttribute('aria-label', '下一块')
    this.pageField = element('input', 'page-field')
    this.pageField.type = 'number'
    this.pageField.min = 1
    this.pageField.setAttribute('aria-label', '跳到分块')
    this.pageField.onchange = () => this.goPage(Number(this.pageField.value) - 1)
    this.pageCount = element('span')
    this.progress = element('input', 'page-slider')
    this.progress.type = 'range'
    this.progress.min = 0
    this.progress.setAttribute('aria-label', '文件位置')
    this.progress.oninput = () => this.goPage(Number(this.progress.value))
    this.pager.append(element('span', 'page-label', '分块'), this.prev, this.pageField, this.pageCount, this.next, this.progress)
    this.updatePager()
  }

  updatePager() {
    const large = this.large
    this.pageField.value = large.page + 1
    this.pageField.max = large.pages.length
    this.pageCount.textContent = `/ ${large.pages.length || '…'}`
    this.progress.max = Math.max(0, large.pages.length - 1)
    this.progress.value = large.page
    this.prev.disabled = !large.page
    this.next.disabled = large.page + 1 >= large.pages.length
  }

  indexUpdated() {
    if (this.disposed) return
    this.format = this.savedFormat = { encoding: this.large.encoding, ending: this.large.ending, mixed: this.large.mixed }
    this.updatePager()
    if (this.large.error) this.tab.message = this.large.error
    if (!this.view && !this.loadingPage && this.large.pages.length) this.goPage(0)
    this.notify()
  }

  async goPage(index, position) {
    const large = this.large
    if (!Number.isInteger(index) || index < 0 || index >= large.pages.length) { this.updatePager(); return false }
    this.flush()
    const token = ++this.pageToken
    this.loadingPage = true
    try {
      const cached = this.states.get(index)
      const original = cached?.original ?? docText(await large.loadPage(index))
      if (token !== this.pageToken || this.disposed) return false
      if (this.view) {
        this.states.delete(large.page)
        this.states.set(large.page, { state: this.view.state, original: this.original, top: this.view.scrollDOM.scrollTop, selection:this.selection })
        if (this.states.size > 12) {
          for (const page of this.states.keys()) {
            if (!large.patches.has(page)) { this.states.delete(page); break }
          }
        }
      }
      const same = this.view && index === large.page
      large.page = index
      this.original = original
      if (!same) {
        this.selection = cached?.selection ?? {}
        this.makeView(large.patches.get(index) ?? original, cached?.state)
      }
      this.updatePager()
      this.render()
      const view = this.view
      requestAnimationFrame(() => {
        if (token !== this.pageToken || this.disposed) return
        if (position === 'end') view.scrollDOM.scrollTop = view.scrollDOM.scrollHeight
        else if (position === 'start') view.scrollDOM.scrollTop = 0
        else if (!same && position === undefined) view.scrollDOM.scrollTop = cached?.top ?? 0
      })
      this.notify()
      return true
    } catch (error) {
      if (!this.disposed) { this.tab.message = String(error.message ?? error); this.notify() }
      return false
    } finally {
      if (token === this.pageToken) this.loadingPage = false
    }
  }

  wheel(event) {
    if (!this.view || this.loadingPage || this.mode !== 'read' || event.ctrlKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return
    const scroller = this.view.scrollDOM
    const atEnd = scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2
    const delta = event.deltaY > 0 && atEnd ? 1 : event.deltaY < 0 && scroller.scrollTop < 1 ? -1 : 0
    const page = this.large.page + delta
    if (delta && page >= 0 && page < this.large.pages.length) {
      event.preventDefault()
      this.goPage(page, delta > 0 ? 'start' : 'end')
    }
  }

  select(from, to, edit = true) {
    if (edit) this.setMode('edit')
    this.view.dispatch({ selection: { anchor: from, head: to }, effects: EditorView.scrollIntoView(from, { y: 'center' }) })
    if (!this.tab.slot.hidden) this.view.focus()
  }

  setMode(mode) {
    if (!this.options.some(([id]) => id === mode)) return
    this.flush()
    this.mode = mode
    this.findBar?.invalidate()
    this.render()
    if (!this.tab.slot.hidden && (mode === 'edit' || mode === 'split')) this.view?.focus()
    this.notify()
  }

  render() {
    clearTimeout(this.renderTimer)
    if (this.parked || this.disposed) return
    const { mode } = this
    if (this.markdown) {
      if (mode === 'read') this.parkEditor()
      else if (!this.view) {
        this.makeView(this.documentText, this.parkedState)
        this.parkedState = null
        this.view.scrollDOM.onscroll = () => { if (this.view?.scrollDOM.clientHeight) this.editScroll = [this.view.scrollDOM.scrollLeft, this.view.scrollDOM.scrollTop] }
        if (this.editScroll) {
          const view = this.view, point = this.editScroll
          requestAnimationFrame(() => { if (this.view === view) view.scrollDOM.scrollTo(...point) })
        }
      }
      if (mode === 'edit') this.dropPreview()
    }
    const view = this.view, doc = this.documentText
    const md = !this.large && (markdownExtensions.has(this.ext) || this.visual) && ['read', 'split'].includes(mode)
    const structured = mode === 'tree' || mode === 'table'
    this.article.hidden = !md
    this.structured.hidden = !structured
    this.editor.hidden = (md && mode === 'read') || structured
    this.layout.classList.toggle('split', mode === 'split')
    const previousCsv = this.csv
    this.csv = null
    if (doc) {
      const readonly = mode === 'read' && !md
      if (view && view.state.readOnly !== readonly) view.dispatch({ effects: access.reconfigure(readOnly(readonly)) })
      if (this.ext === 'csv' && !this.delimiter) this.delimiter = csvDelimiter(doc.line(1).text)
      if (md && !this.previewMarkdown && !this.diagram && this.language !== 'svg') this.loadMarkdown()
      else if (md && this.markdownDoc !== doc) {
        const preview = (value, sourceLines) => this.previewMarkdown(value, this.article, this.outline, this.tab.id, line => {
          if (this.mode === 'split') {
            const position = this.view.state.doc.line(Math.min(this.view.state.doc.lines, sourceLines?.[line - 1] ?? line)).from
            this.select(position, position, false)
          }
        })
        this.markdownDoc = doc
        if (this.diagram) {
          const pre = element('pre'), code = element('code', '', doc.toString())
          pre.append(code); this.article.replaceChildren(pre)
          import('./diagrams.js').then(m => m.drawDiagram(code))
        } else if (this.language === 'svg') {
          if (this.svgUrl) URL.revokeObjectURL(this.svgUrl)
          this.svgUrl = URL.createObjectURL(new Blob([doc.toString()], { type: 'image/svg+xml' }))
          const image = element('img', 'local-vector')
          image.src = this.svgUrl; image.alt = this.tab.name
          image.onerror = () => this.article.replaceChildren(element('p', 'notice', 'SVG 无法显示，请在编辑视图检查源码。'))
          this.article.replaceChildren(image)
        } else if (this.language === 'latex') {
          import('./typeset.js').then(m => m.latexMarkdown(doc.toString())).then(result => {
            if (!this.disposed && this.markdownDoc === doc) { this.headings = preview(result.markdown, result.lines); this.render(); this.notify() }
          }).catch(error => { if (!this.disposed) { this.tab.message = String(error); this.notify() } })
        } else { this.headings = preview(doc); if (this.readTop) this.article.scrollTop = this.readTop }
      }
      if (mode === 'tree') {
        if (jsonPreviewFn) jsonPreviewFn(doc, this.structured, view.state.selection.main.head, (a, b) => this.select(a, b))
        else (jsonPreviewLoading ??= import('./preview.js').then(m => { jsonPreviewFn = m.jsonPreview })).then(() => {
          if (!this.disposed && !this.parked && this.mode === 'tree') { this.render(); this.notify() }
        }).catch(error => { jsonPreviewLoading = null; if (!this.disposed) { this.tab.message = String(error); this.notify() } })
      }
      if (mode === 'table') {
        const window = this.csvWindow()
        if (!window.complete) {
          const notice=element('div','notice')
          notice.append(element('p','','此处有一条记录跨越分块边界，可在源码中查看和编辑。'),button('编辑源码',()=>this.setMode('edit')))
          this.structured.replaceChildren(notice)
          this.outline.hidden=true
          return
        }
        if (previousCsv?.doc === doc && previousCsv.firstRow === window.first) {
          this.csv = previousCsv
        } else if (!csvViewFn) {
          (csvViewLoading ??= import('./csv-view.js').then(m => { csvViewFn = m.csvView })).then(() => {
            if (!this.disposed && !this.parked && this.mode === 'table') { this.render(); this.findBar?.invalidate(); this.notify() }
          }).catch(error => { csvViewLoading = null; if (!this.disposed) { this.tab.message = String(error); this.notify() } })
        } else {
          this.csv = csvViewFn(this.structured, doc, this.selection, change => {
            const focused=this.csv?.input===document.activeElement
            view.dispatch({ changes: change, userEvent: 'input', annotations: isolateHistory.of('full') })
            this.render()
            if (focused) this.csv?.input.focus()
          }, back => this.history(back), () => this.setMode('edit'), window.first, this.delimiter)
          if (this.csv) this.csv.input.oninput = () => this.notify()
        }
      }
      if (!this.editor.hidden) view?.requestMeasure()
    }
    this.outline.hidden = !(md && this.headings && this.outlineOpen)
    this.findBar?.show()
  }

  toggleOutline() { this.outlineOpen = !this.outlineOpen; this.render(); this.notify() }
  activate() {
    if (!document.hidden) this.setVisible(true)
    if (this.mode === 'edit' || this.mode === 'split') this.view?.focus()
    this.view?.requestMeasure()
  }
  flush() { this.csv?.commit() }
  setFormat(change) {
    if (!this.canSave) return
    this.revision++
    this.format = { ...this.format, ...change }
    this.tab.message = ''
    this.notify()
  }
  get dirty() {
    if (this.recovered) return true
    if (this.format.encoding !== this.savedFormat.encoding || this.format.ending !== this.savedFormat.ending || this.format.mixed !== this.savedFormat.mixed) return true
    if (this.csv?.pending()) return true
    if (this.large) return this.large.dirtyPages.size > 0
    const doc = this.documentText
    return !!doc && doc !== this.baseline && !doc.eq(this.baseline)
  }
  get canSave() { return !!this.documentText && (!this.large || (this.large.done && !this.large.error)) }
  get location() {
    const doc = this.documentText
    if (!doc) return '正在读取首屏…'
    const pos = (this.view?.state ?? this.parkedState)?.selection.main.head ?? 0, line = doc.lineAt(pos)
    const number = line.number + (this.large ? this.firstLine(this.large.page) - 1 : 0)
    const suffix = this.large && !this.large.done ? ` · 索引 ${Math.floor(100 * this.large.offset / this.tab.source.size)}%` : ''
    return `行 ${number}，列 ${pos - line.from + 1}${suffix}`
  }
  get strategy() { return this.large ? '分块文本' : this.language ? `${this.language === 'python' ? 'Python' : this.language} · 源码` : '' }
  async findMatches(query,valid) {
    this.flush()
    if(this.large){
      while(valid()&&!this.disposed&&!this.large.done&&!this.large.error)await new Promise(r=>setTimeout(r,70))
      if(!valid()||this.disposed)return []
      if(this.large.error)throw Error(this.large.error)
      return grouped(await this.large.find(query)??[])
    }
    if(this.mode==='read'&&!this.article.hidden){
      const nodes=this.article.querySelectorAll('p,h1,h2,h3,h4,h5,h6,li,pre,td,th')
      return grouped([...nodes].filter(n=>!n.querySelector('p,li,pre,td,th')).map(node=>({node,offsets:offsets(node.textContent,query)})).filter(g=>g.offsets.length))
    }
    if(this.mode==='table'&&this.csv){
      return grouped(this.csv.data.find(query))
    }
    return grouped([{page:0,offsets:offsets(this.view?.state.doc.toString()??'',query)}])
  }
  async showMatch(query,results,index,reveal){
    const hit=results.at(index),g=hit.group
    if(g.node){
      const ranges=[]
      for(const group of results.groups)for(const pos of group.offsets){
        const range=textRange(group.node,pos,pos+query.length), current=g===group&&pos===hit.offset
        ranges.push([range,current]);if(reveal&&current&&range)scrollToRange(range,this.article)
      }
      this.findBar.highlights(ranges);return
    }
    if(g.row!==undefined&&this.csv){
      if(reveal)this.csv.reveal(g.row,g.col)
      const ranges=[]
      for(const cell of this.structured.querySelectorAll('td'))for(const pos of offsets(cell.textContent,query)){
        const range=textRange(cell,pos,pos+query.length),current=+cell.dataset.row===g.row&&+cell.dataset.col===g.col&&pos===hit.offset
        ranges.push([range,current]);if(reveal&&current&&range)scrollToRange(range,cell.closest('.grid-scroll'))
      }
      this.findBar.highlights(ranges);return
    }
    if(this.large&&reveal&&g.page!==this.large.page){if(!await this.goPage(g.page,'match'))return}
    if(this.findBar.results!==results||this.findBar.index!==index||!this.view)return
    if(reveal&&this.editor.hidden){this.mode='edit';this.render();this.notify()}
    const page=this.large?.page??0, group=results.groups.find(s=>s.page===page)
    const current=g.page===page?hit.offset:-1, effects=[changeFind.of(group?{offsets:group.offsets,length:query.length,current}:null)]
    if(reveal&&current>=0)effects.push(EditorView.scrollIntoView(current,{y:'center'}))
    this.view.dispatch({effects})
  }
  clearFind(){if(this.view&&!this.disposed)this.view.dispatch({effects:changeFind.of(null)})}
  history(back) {
    const editingCell = this.csv?.input === document.activeElement
    this.flush()
    if (this.view && (back ? undo : redo)(this.view)) {
      this.render()
      if (editingCell) this.csv?.input.focus({ preventScroll: true })
    }
    this.notify()
  }

  async snapshot(encoding) {
    this.flush()
    const format = encoding ? { ...this.format, encoding } : this.format
    const doc = this.documentText, copy = this.large ? new Map(this.large.patches) : null
    const encoder = await legacyEncoder(format.encoding)
    const saved = () => {
      if (this.large) this.large.markSaved(copy)
      else this.baseline = doc
      if (encoding) this.format = { ...this.format, encoding }
      this.savedFormat = format
      this.recovered = false
    }
    const parts = this.large ? this.large.parts(copy, format, encoder) : [await encodeDoc(doc, format, true, encoder, this.originalText)]
    return { parts, saved }
  }

  destroy() {
    this.disposed = true
    clearTimeout(this.parkTimer)
    if (this.svgUrl) URL.revokeObjectURL(this.svgUrl)
    clearTimeout(this.renderTimer)
    this.large?.destroy()
    this.view?.destroy()
  }
}
