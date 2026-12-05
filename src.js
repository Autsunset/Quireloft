import './style.css'
import { setupPrint } from './lib/print.js'
import { invoke } from '@tauri-apps/api/core'
import { textExtensions, extensionOf, fileName, decodeText, detectEncoding, textFormat, formatSize } from './lib/text.js'
import { browserSource, nativeSource, desktop, pathKey, pickFiles, pickDestination, writeParts, confirmDiscard } from './lib/files.js'
import { watchWindow } from './lib/window.js'
import { needsPages } from './lib/large-file.js'
import { element, button, svgIcon } from './lib/dom.js'
import { Workspace } from './lib/workspace.js'
import { FindBar } from './lib/find-bar.js'
import { FileLibrary } from './lib/file-library.js'
import { nativeItem, browserFile, droppedItems, inputSelection } from './lib/library-files.js'
import { setupSettings, preferences } from './lib/settings.js'
import { setupFormatMenu } from './lib/format-menu.js'
import { ui, message as label } from './lib/locale.js'
import { BinaryPane, imageTypes, mediaTypes } from './lib/binary-pane.js'

const el = id => document.getElementById(id)
const officeExtensions = 'docx docm dotx dotm doc dot wps wpt rtf xlsx xlsm xltx xltm xlam xls xlt xla xlsb et ett ods ots fods odt ott odm fodt odp otp fodp odg otg fodg odf ppt pptx pptm pot potx potm pps ppsx ppsm dps dpt epub ofd xps oxps vsdx vsdm vstx vstm pages numbers key'.split(' ')
const visualExtensions = [...Object.keys(imageTypes), ...Object.keys(mediaTypes)]
const cadExtensions = ['dwg','dxf']
const filters = [{ name: '所有文件', extensions: ['*'] }, { name: '文本和代码', extensions: textExtensions }, { name: '办公文档与电子书', extensions: [...officeExtensions, 'pdf'] }, { name: 'CAD 图纸', extensions: cadExtensions }, { name: '图片与音视频', extensions: visualExtensions }]
const initialText = '# 在页间读写\n\n打开一份文档，或直接在这里开始写。\n\n## 阅读与编辑\n\n选择「编辑」修改这份随笔，或在「分栏」里一边写一边看排版。左侧目录可以跳到对应的标题。\n\n## 在文档间切换\n\n按 **Ctrl+O** 打开一个或多个本地文件。点击上方的标签回到之前的文档，光标、选区和滚动位置会保留。\n'
const tabs = []
const appTitle = document.title
const sampleInEnglish = '# Reading and writing in Quireloft\n\nOpen a document or start writing here.\n\n## Read and edit\n\nChoose Edit to change this note. Use Split to see your source and preview side by side. Select a heading in the outline to jump to it.\n\n## Switch documents\n\nPress **Ctrl+O** to open one or more local files. Select a tab to return to its cursor and scroll position.\n'
let active, sequence = 0, untitled = 0, chromeFrame = 0
let emptyMessage = ''
let quitting = false
let starting = true, finishStartup
const startupReady = new Promise(resolve => { finishStartup = resolve })
const printDocument = setupPrint(() => active?.pane, report)
const unrestoredDrafts = []
const workspace = new Workspace(el('panes'), el('tabs'), tabs, activate, async () => {
  try {
    const files = desktop ? await pickFiles(filters, false) : await inputSelection(false)
    if (files?.length) {
      const item = desktop ? nativeItem(files[0]) : browserFile(files[0])
      if (await openEntries([item])) return tabs.find(tab => tab.fileKey === item.key)
    }
  } catch (error) { report(error) }
})
const library = new FileLibrary(item => openEntries([item]))
const settings = setupSettings(key => {
  if (key === 'language') library.drawRecents(library.recent.entries)
  for (const tab of tabs) tab.pane?.applyPreferences?.(key)
  scheduleChrome()
}, report)
const showFormat = setupFormatMenu(() => active, reopenDocument, (tab, encoding) => saveDocument(false, tab, encoding))

function newTab(name, source, fileKey) {
  const id = `tab-${++sequence}`
  const slot = element('section', 'pane')
  slot.id = `panel-${id}`
  slot.setAttribute('role', 'tabpanel')
  slot.setAttribute('aria-labelledby', id)
  const holder = element('div', 'tab-holder')
  const label = button('', () => activate(tab))
  label.className = 'tab'
  label.id = id
  label.setAttribute('role', 'tab')
  label.setAttribute('aria-controls', slot.id)
  const icon = element('span', 'tab-icon')
  icon.setAttribute('aria-hidden', 'true')
  const caption = element('span', 'tab-caption', name)
  label.append(icon, caption)
  const close = button('', () => closeTab(tab), `关闭 ${name}`)
  close.className = 'close-tab'
  close.append(svgIcon('M6 6l12 12M18 6 6 18', 12))
  close.setAttribute('aria-label', `关闭 ${name}`)
  holder.append(label, close)
  const tab = { id, name, ext: extensionOf(name), source, diskFile: source?.file, fileKey, path: source?.path, stamp: source?.stamp, slot, holder, label, caption, close }
  holder.onmousedown = event => {
    if (event.button === 1) event.preventDefault()
  }
  holder.onauxclick = event => {
    if (event.button !== 1) return
    event.preventDefault()
    closeTab(tab)
  }
  slot.append(element('p', 'notice', '正在打开文件…'))
  tabs.push(tab)
  el('tabs').append(holder)
  workspace.add(tab, active)
  activate(tab)
  return tab
}
function scheduleChrome() {
  if (!chromeFrame) chromeFrame = requestAnimationFrame(() => { chromeFrame = 0; updateChrome() })
}
document.addEventListener('visibilitychange', updateChrome)
function updateChrome() {
  workspace.update(active)
  library.setCurrent(active?.fileKey)
  for (const tab of tabs) {
    const current = tab === active
    tab.pane?.setVisible?.(!document.hidden && tab.group?.current === tab && (!workspace.zoomed || workspace.zoomed === tab.group))
    tab.holder.dataset.format = tab.ext
    tab.holder.classList.toggle('active', current)
    tab.holder.classList.toggle('also-visible', !current && tab.group?.current === tab)
    tab.holder.classList.toggle('changed', !!tab.pane?.dirty)
    tab.label.setAttribute('aria-selected', String(current))
    tab.label.tabIndex = current ? 0 : -1
    tab.caption.textContent = tab.name
    tab.label.title = `${tab.path || tab.name}\n${ui('中键关闭标签，拖动调整顺序，拖到文档边缘分屏')}`
    tab.close.setAttribute('aria-label', label('关闭 {0}', tab.name))
    tab.close.title = label('关闭 {0}', tab.name)
  }
  const { name = '', ext = '', source, pane, message, saving } = active ?? {}
  el('document-bar').hidden = el('panes').hidden = !active
  el('empty-state').hidden = !!active
  el('title').textContent = name
  el('file-tag').textContent = ext.toUpperCase()
  el('file-tag').hidden = !ext
  el('file-tag').dataset.format = ext
  el('format').textContent = ui(pane?.details ?? '')
  showFormat(active)
  el('strategy').textContent = ui(pane?.strategy) || (source ? formatSize(source.size) : '')
  el('location').textContent = pane?.surface?.sheet !== undefined ? pane.location : ui(pane?.location ?? '')
  const status = message || (pane?.dirty ? '有未保存的更改' : pane ? '就绪' : '正在打开文件…')
  el('status').textContent = ui(saving ? '正在保存…' : active?.reopening ? '正在重新读取…' : active ? status : emptyMessage)
  el('status').classList.toggle('changed', !!pane?.dirty)
  el('print-document').disabled = !pane || !!pane.failed || (pane.createPrintFrame && !pane.count)
  el('save').disabled = !pane?.canSave || !!saving || !!active?.reopening
  el('save-as').disabled = !(pane?.canSave || pane?.saveCopy) || !!saving || !!active?.reopening
  const modes = el('modes'), options = pane?.options ?? []
  const signature = options.map(([id, text]) => `${id}/${text}`).join(',')
  if (modes.dataset.options !== signature) {
    modes.dataset.options = signature
    modes.replaceChildren(...options.map(([id, label]) => {
      const b = button(label, () => active?.pane?.setMode(id)); b.id = id; return b
    }))
  }
  for (const b of modes.children) b.setAttribute('aria-pressed', String(b.id === pane?.mode))
  const outline = el('outline')
  outline.hidden = !(pane?.headings && ['read', 'split'].includes(pane.mode))
  outline.setAttribute('aria-pressed', String(!!pane?.outlineOpen))
  document.title = active ? `${pane?.dirty ? '• ' : ''}${name} · ${ui('页间')}` : ui(appTitle)
}
function activate(tab, restoreFocus = true) {
  if (!tab || tab.disposed) return
  if (active === tab && !restoreFocus) return
  if (active && active !== tab) {
    active.pane?.flush()
    if (preferences.autoSave === 'switch') autoSave(active)
  }
  emptyMessage = ''
  active = tab
  workspace.show(tab)
  if (restoreFocus) tab.pane?.activate?.()
  updateChrome()
  tab.label.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}
function attach(tab, pane) {
  if (tab.disposed) { pane.destroy(); return }
  tab.pane?.findBar?.close(false)
  tab.pane?.destroy()
  tab.pane = pane
  tab.slot.replaceChildren(pane.dom)
  if (pane.findMatches) pane.findBar = new FindBar(pane, tab.slot)
  tab.slot.onkeydown = e => {
    if (e.key === 'Escape' && !e.isComposing && pane.findBar && !pane.findBar.dom.hidden) { e.preventDefault(); pane.findBar.close() }
  }
  if (tab === active && pane.mode === 'edit') pane.view?.focus()
  updateChrome()
}
async function blank(name, text = '', mode = 'edit', format) {
  const { TextPane } = await import('./lib/text-pane.js')
  await TextPane.prepare(extensionOf(name))
  const tab = newTab(name)
  attach(tab, new TextPane(tab, { text, mode, format }, scheduleChrome))
  return tab
}
function remove(tab) {
  const i = tabs.indexOf(tab)
  if (i < 0) return
  const hadTabFocus = tab.holder.contains(document.activeElement)
  tab.disposed = true
  tab.pane?.findBar?.close(false)
  tab.pane?.destroy()
  tab.source?.close?.().catch(() => {})
  tabs.splice(i, 1)
  const next = workspace.leave(tab,i)
  tab.holder.remove(); tab.slot.remove()
  if (active === tab) {
    active = null
    if (next) activate(next)
    else {
      updateChrome()
      el('open').focus({ preventScroll: true })
    }
  } else updateChrome()
  if (hadTabFocus) active?.label.focus({ preventScroll: true })
}
async function closeTab(tab) {
  if (!tab || tab.closing || tab.disposed) return
  if (tab.saving) { tab.message = '保存完成后即可关闭'; updateChrome(); return }
  tab.closing = true
  try {
    tab.pane?.flush()
    if (tab.pane?.dirty && !await confirmDiscard(label('放弃「{0}」尚未保存的更改？', tab.name))) return
    remove(tab)
  } catch (error) { report(error, tab) }
  finally { tab.closing = false }
}
function report(error, tab = active) {
  const target = tab && !tab.disposed ? tab : active
  const message = String(error.message ?? error)
  if (target) target.message = message
  else emptyMessage = message
  updateChrome()
}
async function makeTextPane(tab, encoding, sample, paged, notify = scheduleChrome) {
  const { TextPane } = await import('./lib/text-pane.js')
  await TextPane.prepare(tab.ext)
  const source = tab.source
  if (paged) return new TextPane(tab, { paged: true, format: { encoding, ending: '\n', mixed: false } }, notify)
  const bytes = source.size === sample.length ? sample : await source.read(0, source.size)
  encoding ??= detectEncoding(bytes)
  const text = decodeText(bytes, true, encoding)
  return new TextPane(tab, { text, format: textFormat(bytes, text, encoding) }, notify)
}

async function reopenDocument(tab, encoding) {
  if (!tab || tab.disposed || tab.saving || tab.reopening || tab.closing) return
  tab.reopening = true; updateChrome()
  let source, candidate
  try {
    source = tab.path ? await nativeSource(tab.path) : browserSource(tab.diskFile)
    const provisional = { ...tab, source, message: '' }
    if (encoding === 'hex') {
      candidate = new BinaryPane(provisional, () => {})
      await candidate.init(true)
    } else {
      const sample = await source.read(0, Math.min(source.size, 128 * 1024))
      candidate = await makeTextPane(provisional, encoding, sample, needsPages(tab.ext, source.size, sample), () => {})
      if (candidate.large && !await candidate.large.checked) throw Error(candidate.large.error)
    }
    if (tab.disposed || tab.closing) return
    const oldPane = tab.pane
    oldPane.flush()
    const revision = oldPane.revision
    if (oldPane.dirty && !await confirmDiscard(label('重新打开「{0}」将放弃未保存的更改。继续吗？', tab.name))) return
    oldPane.flush()
    if (tab.disposed || tab.closing || oldPane !== tab.pane || revision !== oldPane.revision) return
    const previous = tab.source
    tab.source = source
    if (tab.path) tab.stamp = source.stamp
    tab.message = ''
    candidate.tab = tab
    candidate.notify = scheduleChrome
    attach(tab, candidate)
    candidate = source = null
    await previous?.close?.()
  } catch (error) { if (!tab.disposed) report(error, tab) }
  finally {
    candidate?.destroy()
    await source?.close?.()
    tab.reopening = false; updateChrome()
  }
}

async function load(tab, forced) {
  try {
    const source = tab.source
    if (!forced && imageTypes[tab.ext] === 'image/tiff') {
      const { TiffPane } = await import('./lib/tiff-pane.js')
      return !tab.disposed && await TiffPane.open(tab, scheduleChrome, pane => attach(tab, pane))
    }
    if (cadExtensions.includes(tab.ext)) {
      const { CadPane } = await import('./lib/cad-pane.js')
      return !tab.disposed && await CadPane.open(tab,scheduleChrome,pane => attach(tab,pane))
    }
    if (!forced && (tab.ext === 'pdf' || officeExtensions.includes(tab.ext))) {
      const Pane = tab.ext === 'pdf' ? (await import('./lib/pdf-pane.js')).PdfPane : (await import('./lib/office-pane.js')).OfficePane
      if (!tab.disposed) await Pane.open(tab, scheduleChrome, pane => attach(tab, pane))
      return !tab.disposed
    }
    const sample = await source.read(0, Math.min(source.size, 128 * 1024))
    if (tab.disposed) return false
    const generic = !textExtensions.includes(tab.ext)
    const encoding = forced || detectEncoding(sample, sample.length === source.size)
    async function binary(hexOnly = false) {
      if (tab.disposed) return false
      const pane = new BinaryPane(tab, scheduleChrome)
      attach(tab, pane)
      await pane.init(hexOnly)
      scheduleChrome()
      return !tab.disposed
    }
    if (forced === 'hex') return await binary(true)
    if (!forced && (visualExtensions.includes(tab.ext) || (generic && !encoding.startsWith('utf-16') && sample.some(b => b < 9 || (b > 13 && b < 32))))) return await binary()
    if (!needsPages(tab.ext, source.size, sample)) {
      try { attach(tab, await makeTextPane(tab, forced, sample, false)); return !tab.disposed }
      catch (error) {
        tab.message = `${error.message ?? error} 可点击右下角编码重新打开。`
        return await binary(true)
      }
    }
    const pane = await makeTextPane(tab, encoding, sample, true)
    attach(tab, pane)
    if (await pane.large.checked) return !tab.disposed
    if (tab.pane !== pane) return !tab.disposed
    if (!tab.disposed && !pane.dirty) { tab.message = `${pane.large.error} 可点击右下角编码重新打开。`; return await binary(true) }
    return false
  } catch (error) {
    if (!tab.disposed) { remove(tab); report(`「${tab.name}」：${error.message ?? error}`) }
    return false
  }
}
async function prepareFile(item) {
  const findOpen = () => tabs.find(tab => tab.fileKey === item.key)
  let tab = findOpen()
  if (!tab) {
    const source = item.path ? await nativeSource(item.path) : browserSource(item.file ?? await (item.getFile ? item.getFile() : item.handle.getFile()))
    tab = findOpen()
    if (!tab) {
      tab = newTab(item.name, source, item.key)
      tab.opened = load(tab)
      return tab
    }
    await source.close?.()
  }
  activate(tab)
  if (tab.pane?.failed) {
    const failed = tab.pane
    failed.failed = false
    tab.opened = (async () => {
      let fresh
      try {
        fresh = item.path ? await nativeSource(item.path) : browserSource(item.file ?? await (item.getFile ? item.getFile() : item.handle.getFile()))
      } catch (error) {
        failed.failed = true
        if (!tab.disposed) report(error, tab)
        return false
      }
      if (tab.disposed) { await fresh.close?.(); return false }
      const previous = tab.source
      tab.source = fresh; tab.stamp = fresh.stamp; tab.diskFile = fresh.file
      await previous.close?.()
      return load(tab)
    })()
  }
  return tab
}

async function openEntries(entries) {
  if (quitting) return false
  const results = []
  for (const value of entries) {
    const item = typeof value === 'string' ? nativeItem(value) : value instanceof File ? browserFile(value) : value
    if (item.folder) { results.push(library.displayFolder(item)); continue }
    const opening = prepareFile(item).catch(error => { report(`无法打开「${item.name}」：${error.message ?? error}`) })
    const ready = opening.then(tab => tab ? tab.opened ?? true : false)
    library.recent.remember(item, ready)
    results.push(ready)
    // Reserve tab order without waiting for Office parsing or text indexing.
    await opening
  }
  return (await Promise.all(results)).some(Boolean)
}
async function openDocuments() {
  if (desktop) { const paths = await pickFiles(filters); if (paths) await openEntries(paths) }
  else el('file').click()
}
function askName(title, value, extensions) {
  const dialog = el('filename'), input = el('filename-input')
  if (dialog.open) return Promise.resolve(null)
  el('filename-title').textContent = title
  el('name-error').textContent = ''
  input.value = value
  dialog.returnValue = 'cancel'
  dialog.querySelector('form').onsubmit = e => {
    const name = input.value.trim()
    const ext = extensionOf(name)
    const wrongType = extensions ? !extensions.includes(ext) : ext === 'pdf' || officeExtensions.includes(ext) || visualExtensions.includes(ext) || cadExtensions.includes(ext)
    if (!name || /[<>:"/\\|?*\u0000-\u001f]/.test(name) || wrongType) {
      e.preventDefault(); el('name-error').textContent = extensions ? label('请输入有效文件名，扩展名可用 {0}。', extensions.join(', ')) : '请输入有效的文件名。'
    }
  }
  dialog.showModal()
  input.focus(); input.setSelectionRange(0, Math.max(0, value.lastIndexOf('.')))
  return new Promise(resolve => dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok' ? input.value.trim() : null), { once: true }))
}
async function newDocument() {
  const name = await askName('新建文本文档', `${ui('未命名')}-${untitled + 1}.md`)
  if (name) { untitled++; await blank(name, '', 'edit', { ...settings.defaults }) }
}
function autoSave(tab) {
  if (desktop && !starting && !quitting && tab?.path && tab.pane?.dirty && (!tab.pane.exportExtension || tab.pane.exportExtension === tab.ext) && !tab.closing) return saveDocument(false, tab)
}
async function saveDocument(as = false, tab = active, encoding) {
  const pane = tab?.pane
  if (!pane || tab.saving || tab.reopening || !(pane.canSave || (as && pane.saveCopy))) return
  pane.flush()
  tab.saving = true; updateChrome()
  try {
    if (as && pane.saveCopy) { await pane.saveCopy(); return }
    const ext = pane.exportExtension || tab.ext
    const suggested = pane.exportExtension ? tab.name.replace(/\.[^.]+$/, `.${ext}`) : tab.name
    let path = tab.path, name = suggested
    const mustChoose = as || !path || ext !== tab.ext
    if (desktop && mustChoose) {
      path = await pickDestination(ext === tab.ext && tab.path ? tab.path : suggested, ext ? [{ name: label('{0} 文件', ext.toUpperCase()), extensions: [ext] }] : undefined)
      if (!path) return
      name = fileName(path)
    } else if (!desktop && as) {
      name = await askName('另存为', suggested, [ext]); if (!name) return
    }
    if (extensionOf(name) !== ext) throw Error(`请使用 .${ext} 扩展名。`)
    if (path && tabs.some(other => other !== tab && other.path && pathKey(other.path) === pathKey(path))) throw Error('目标文件已在另一个标签中打开，请选择其他文件名。')
    const snapshot = await pane.snapshot(encoding)
    const expected = desktop && tab.path && pathKey(tab.path) === pathKey(path) ? tab.stamp : undefined
    const stamp = await writeParts(snapshot.parts, tab.source, name, path, expected)
    snapshot.saved()
    if (desktop) {
      if (mustChoose) library.recent.remember(nativeItem(path))
      tab.path = path; tab.fileKey = pathKey(path); tab.stamp = stamp
    } else tab.diskFile = stamp
    if (desktop || as || ext !== tab.ext) { tab.name = name; tab.ext = ext }
    tab.message = pane.dirty ? '已保存快照，仍有新的更改' : desktop ? '已保存' : '已发起下载'
  } catch (error) { report(error, tab) }
  finally { tab.saving = false; updateChrome() }
}

el('new').onclick = newDocument
el('sample-note').onclick = async () => {
  const english = document.documentElement.lang === 'en'
  const sample = await blank(english ? 'Sample note.md' : '随笔.md', english ? sampleInEnglish : initialText, 'read')
  sample.sample = true
}
el('open').onclick = el('empty-open').onclick = () => openDocuments().catch(report)
el('print-document').append(svgIcon('M7 8V3h10v5M7 17H4V9h16v8h-3M7 14h10v7H7zM17 11h1',17))
el('print-document').onclick = printDocument
el('save').onclick = () => saveDocument()
el('save-as').onclick = () => saveDocument(true)
el('outline').onclick = () => active?.pane?.toggleOutline()
el('filename-cancel').onclick = () => el('filename').close('cancel')
el('file').onchange = event => { const files = [...event.target.files]; event.target.value = ''; openEntries(files).catch(report) }
el('tabs').onkeydown = e => {
  if (!active || !['ArrowLeft','ArrowRight','Home','End','Delete'].includes(e.key)) return
  e.preventDefault()
  if (e.key === 'Delete') { closeTab(tabs.find(tab => tab.holder.contains(e.target)) ?? active); return }
  const i = e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : (tabs.indexOf(active) + (e.key === 'ArrowLeft' ? -1 : 1) + tabs.length) % tabs.length
  activate(tabs[i]); tabs[i].label.focus()
}
document.addEventListener('keydown', e => {
  if (e.isComposing || e.keyCode === 229 || e.altKey || !(e.ctrlKey || e.metaKey) || document.querySelector('dialog[open]')) return
  if (e.defaultPrevented) return
  const key = e.key.toLowerCase()
  const pane = active?.pane
  const actions = {
    p: printDocument, n: newDocument, o: e.shiftKey ? () => library.choose() : openDocuments, s: () => saveDocument(e.shiftKey), w: () => closeTab(active),
    f: () => pane?.findBar?.open(),
    tab: () => { if (active) activate(tabs[(tabs.indexOf(active) + (e.shiftKey ? -1 : 1) + tabs.length) % tabs.length]) },
  }
  if (pane?.mode==='edit' && pane.surface?.tools && !e.target.closest('.find-bar')) {
    for(const [shortcut,key] of [['b','bold'],['i','italic'],['u','underline']]) {
      actions[shortcut]=()=>pane.surface.tools.controls.get(key).click()
    }
  }
  if (pane?.history && (!pane.view || ['table','tree'].includes(pane.mode)) && !e.target.matches('input,textarea,[contenteditable="true"],[contenteditable="plaintext-only"]')) {
    actions.z = () => pane.history(!e.shiftKey); actions.y = () => pane.history(false)
  }
  if (actions[key]) { e.preventDefault(); Promise.resolve(actions[key]()).catch(error => report(error)) }
}, true)
if (!desktop) {
  let dragDepth = 0
  const dropOverlay = el('drop-overlay')
  const showDrop = yes => { if (dropOverlay) dropOverlay.hidden = !yes }
  document.addEventListener('dragenter', e => {
    if (!e.dataTransfer?.types.includes('Files')) return
    dragDepth++
    showDrop(true)
  })
  document.addEventListener('dragover', e => {
    if (e.dataTransfer?.types.includes('Files')) { e.preventDefault(); showDrop(true) }
  })
  document.addEventListener('dragleave', () => {
    if (dragDepth > 0 && --dragDepth === 0) showDrop(false)
  })
  document.addEventListener('drop', e => {
    dragDepth = 0; showDrop(false)
    if (!e.dataTransfer?.types.includes('Files')) return
    e.preventDefault()
    droppedItems(e.dataTransfer).then(openEntries).catch(report)
  })
  window.addEventListener('blur', () => { dragDepth = 0; showDrop(false) })
  window.addEventListener('beforeunload', e => { if (preferences.confirmClose || tabs.some(t => t.pane?.dirty || t.saving)) { e.preventDefault(); e.returnValue = '' } })
}

async function storeSession() {
  const entries = [], root = library.root
  let current = null
  for (const tab of tabs) {
    const pane = tab.pane, draft = preferences.hotExit && pane?.dirty
    if (pane?.failed) continue
    if (!draft && !preferences.restore) continue
    if (!draft && !tab.path && pane?.dirty) continue
    const entry = { name:tab.name,path:tab.path ?? null,stamp:tab.stamp,mode:pane?.mode,sample:tab.sample,
      format:pane?.format,hex:!!pane?.bytes,draft:null }
    if (draft) {
      if (!pane.canSave) throw Error(`「${tab.name}」的草稿尚未就绪，请稍后再退出。`)
      const snapshot = await pane.snapshot(pane.format ? 'utf-8-bom' : undefined)
      entry.draft = await invoke('new_session_draft')
      await writeParts(snapshot.parts,tab.source,tab.name,entry.draft)
      if (!pane.format) entry.sourceExtension = pane.exportExtension || tab.ext
    } else if (pane?.dirty && tab.path) {
      // Closing with hot exit off discards format edits together with document edits.
      entry.format = pane.savedFormat
    }
    if (tab === active) current = entries.length
    entries.push(entry)
  }
  await invoke('save_session',{session:{folder:preferences.restore ? root?.path ?? null : null,
    tabs:[...entries,...unrestoredDrafts],active:current,sidebar:preferences.restore && !library.panel.hidden}})
}

async function restoreSession() {
  const previous = await invoke('load_session')
  if (!previous) return
  const messages = [], restored = []
  if (previous.folder && preferences.restore) {
    await library.displayFolder(nativeItem(previous.folder,true),false)
    if (!previous.sidebar) library.show(false)
  }
  for (const [index,entry] of previous.tabs.entries()) {
    if (!entry.draft && !preferences.restore) continue
    let tab
    try {
      if (entry.draft || entry.path) {
        const source = await nativeSource(entry.draft || entry.path)
        tab = newTab(entry.name,source,entry.path ? pathKey(entry.path) : undefined)
        tab.path = entry.path || undefined
        tab.stamp = entry.draft ? entry.stamp : source.stamp
        tab.sourceExtension = entry.sourceExtension
        const encoding = entry.draft && entry.format ? 'utf-8-bom' : entry.hex ? 'hex' : entry.stamp === source.stamp ? entry.format?.encoding : undefined
        tab.opened = load(tab,encoding)
        if (!await tab.opened) throw Error('无法读取文档。')
        if (entry.draft) {
          if (entry.format && !tab.pane.format) throw Error('无法读取文本草稿。')
          if (entry.format) tab.pane.format = { ...entry.format }
          tab.pane.recovered = true
        }
        if (entry.mode && tab.pane.options?.some(([key])=>key===entry.mode)) tab.pane.setMode(entry.mode)
      } else tab = await blank(entry.name,entry.sample ? (entry.name === 'Sample note.md' ? sampleInEnglish : initialText) : '',entry.mode,entry.format)
      tab.sample = entry.sample
      restored[index] = tab
      const number = /^(?:未命名|Untitled)-(\d+)\./.exec(entry.name)
      if (number) untitled = Math.max(untitled,Number(number[1]))
    } catch (error) {
      if (tab && !tab.disposed) remove(tab)
      if (entry.draft) unrestoredDrafts.push(entry)
      messages.push(`「${entry.name}」${error.message ?? error}`)
    }
  }
  if (restored[previous.active]) activate(restored[previous.active])
  if (messages.length) report(messages.join(' · '))
}

async function mayClose() {
  if (starting) await startupReady
  if (tabs.some(t => t.saving || t.reopening)) { report('文件操作进行中，完成后即可关闭窗口。'); return false }
  for (const tab of tabs) tab.pane?.flush()
  const dirty = tabs.filter(t => t.pane?.dirty)
  if (dirty.length && !preferences.hotExit) {
    if (!await confirmDiscard(label('放弃 {0} 尚未保存的更改？', dirty.map(t => `“${t.name}”`).join(', ')))) return false
  } else if (preferences.confirmClose && !await confirmDiscard('关闭页间窗口？','关闭窗口')) return false
  quitting = true; document.body.inert = true
  try { await storeSession(); return true }
  catch (error) { quitting = false; document.body.inert = false; report(`无法保存退出会话：${error.message ?? error}`); return false }
}
function start(opened) {
  starting = false
  finishStartup()
  if (!opened && !tabs.length && !library.root && preferences.startNew) blank(`${ui('未命名')}-${++untitled}.md`,'','edit',settings.defaults).catch(report)
  else updateChrome()
}
if (desktop) {
  window.addEventListener('blur', () => {
    if (preferences.autoSave !== 'off' && !document.querySelector('dialog[open]')) autoSave(active)
  })
  watchWindow(openEntries,mayClose,report,preferences,() => restoreSession().catch(report)).then(start).catch(error=>{ start(); report(error) })
} else start()
