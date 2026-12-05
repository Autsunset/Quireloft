import { element } from './dom.js'
import { parseCsv } from './csv.js'
import { ui } from './locale.js'

function bitmap(canvas) {
  if (!canvas?.width || !canvas.height || canvas.hidden) return
  const copy = element('canvas')
  copy.width = canvas.width
  copy.height = canvas.height
  copy.getContext('2d').drawImage(canvas, 0, 0)
  return copy
}

// Native beforeprint is synchronous. Use the currently displayed content when
// the print dialog was opened directly by a browser instead of by the app.
function currentContent(pane, root) {
  if (!pane) return
  if (pane.csv) {
    const table = element('table')
    const { data } = pane.csv
    for (let r = 0; r < data.rowCount; r++) {
      const tr = table.insertRow()
      const selected = r === (pane.selection.row ?? 0)
      const col = pane.selection.col ?? 0
      for (let c = 0; c < Math.max(data.rowSize(r), selected ? col + 1 : 0); c++)
        tr.insertCell().textContent = selected && c === col ? pane.csv.input.value : data.value(r, c)
    }
    root.append(table)
    return
  }
  const prose = pane.dom.querySelector('.prose:not([hidden])')
  if (prose?.childElementCount) {
    root.append(prose.cloneNode(true))
    return
  }
  if (pane.documentText) {
    root.append(element('pre', '', pane.documentText.toString()))
    return
  }
  const content = pane.dom.querySelector('.word-paper,.sheet-grid,.local-image,.binary-pane pre')
  if (content) {
    const copy = content.cloneNode(true)
    if (copy.matches('table')) {
      copy.querySelectorAll('thead, .row-number, .sheet-spacer').forEach(n => n.remove())
      copy.querySelectorAll('[aria-selected]').forEach(n => n.removeAttribute('aria-selected'))
      if (pane.surface.pending()) {
        const cell = copy.querySelector(`[data-row="${pane.surface.r}"][data-col="${pane.surface.c}"]`)
        if (cell) cell.textContent = pane.surface.input.value
      }
    }
    root.append(copy)
    return
  }
  const canvas = pane.rendered?.get(pane.page)?.canvas ?? pane.canvas
  const copy = bitmap(canvas)
  if (copy) root.append(copy)
}

export function setupPrint(current, report) {
  const root = element('section', 'print-document')
  document.body.append(root)
  let job
  function clear() {
    root.replaceChildren()
    if (job?.ready && !job.frame) {
      job.urls.forEach(url => URL.revokeObjectURL(url))
      job = null
    }
  }
  window.addEventListener('beforeprint', () => {
    if (job?.ready && !job.frame) return
    root.replaceChildren()
    currentContent(current(), root)
  })
  window.addEventListener('afterprint', clear)
  async function print() {
    const pane = current()
    if (!pane || job) return
    const task = job = { urls: [], ready: false }
    const draft = element('section')
    draft.hidden = true
    document.body.append(draft)
    try {
      if (pane.info?.kind && !pane.loaded) throw Error(ui('当前没有可打印的文档内容。'))
      if (pane.markdown && pane.mode === 'split' && pane.markdownDoc !== pane.documentText) pane.render()
      const target = pane.surface?.printTo ? pane.surface : pane
      if (pane.large) {
        if (!await pane.large.checked) throw Error(pane.large.error || '文档尚未就绪。')
        pane.flush()
        const parts = []
        for (const index of pane.large.pages.keys()) {
          parts.push(pane.large.patches.get(index)?.toString() ?? await pane.large.loadPage(index))
        }
        const value = parts.join('')
        if (pane.mode === 'table') {
          const table = element('table')
          const data = parseCsv(value, pane.delimiter)
          for (let r = 0; r < data.rowCount; r++) {
            const tr = table.insertRow()
            for (let c = 0; c < data.rowSize(r); c++) tr.insertCell().textContent = data.value(r, c)
          }
          draft.append(table)
        } else draft.append(element('pre','',value))
      } else if (pane.createPrintFrame) {
        const {printSettings}=await import('./pdf-print-settings.js')
        task.settings=await printSettings(pane)
        if (!task.settings || current()!==pane) return
        await pane.printTo(draft,task.urls,task.settings)
      } else if (target.printTo) await target.printTo(draft, task.urls)
      else currentContent(pane, draft)
      if (!draft.childElementCount) throw Error(ui('当前没有可打印的文档内容。'))
      await Promise.all(Array.from(draft.querySelectorAll('img[src]'), img => img.decode().catch(() => {})))
      if (current() !== pane || pane.disposed || job !== task) return
      if (pane.createPrintFrame) {
        const frame = task.frame = pane.createPrintFrame(task.settings)
        const printWindow = frame.contentWindow
        printWindow.document.body.replaceChildren(...Array.from(draft.childNodes))
        await Promise.all(Array.from(printWindow.document.images, img => img.decode()))
        if (current() !== pane || pane.disposed) return
        printWindow.addEventListener('afterprint', () => setTimeout(() => {
          frame.remove()
          task.urls.forEach(url => URL.revokeObjectURL(url))
          if (job === task) job = null
        }, 0), {once:true})
        task.ready = true
        const title = document.title
        document.title = pane.tab.name
        try { printWindow.print() }
        finally { if (document.title === pane.tab.name) document.title = title }
        return
      }
      root.replaceChildren(...Array.from(draft.childNodes))
      task.ready = true
      window.print()
    } catch (error) { task.ready = false; report(error) }
    finally {
      draft.remove()
      if (job === task && !task.ready) {
        task.frame?.remove()
        task.urls.forEach(url => URL.revokeObjectURL(url))
        job = null
        root.replaceChildren()
      }
    }
  }
  window.addEventListener('quireloft-print', print)
  return print
}
