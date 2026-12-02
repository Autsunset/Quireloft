import { message } from './locale.js'
import { button, element, svgIcon } from './dom.js'
import { listChildren, pickFolder, RecentItems } from './library-files.js'

const byId = id => document.getElementById(id)
const compare = new Intl.Collator('zh-CN', { numeric: true, sensitivity: 'base' })

function icon(folder) {
  return folder
    ? svgIcon('M3 7a2 2 0 0 1 2-2h4.2l2 2H19a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z', 15, 'ql-icon folder-svg')
    : svgIcon('M6 4a2 2 0 0 1 2-2h6l5 5v13a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4Zm8-2v5h5', 14, 'ql-icon file-svg')
}

export class FileLibrary {
  mode = 'folder'
  expanded = new Set()

  constructor(openDocument) {
    this.openDocument = openDocument
    this.panel = byId('file-library')
    this.toggle = byId('library-toggle')
    this.recent = new RecentItems(entries => this.drawRecents(entries), text => this.message(text))
    this.toggle.onclick = () => this.show(this.panel.hidden)
    byId('library-backdrop').onclick = () => this.show(false)
    byId('show-folders').onclick = () => this.switchView('folder')
    byId('show-recents').onclick = () => this.switchView('recent')
    byId('choose-folder').onclick = byId('empty-folder').onclick = () => this.choose()
    byId('refresh-folder').onclick = () => this.displayFolder(this.root, false)
    byId('clear-recents').onclick = () => this.recent.forget()
    this.panel.onkeydown = event => {
      if (event.key === 'Escape' && !event.isComposing) { event.preventDefault(); this.show(false) }
    }
    byId('folder-tree').onkeydown = event => this.navigateTree(event)
    this.recent.refresh()
  }

  message(text = '') {
    byId('library-message').textContent = text
  }

  show(visible) {
    const wasHidden = this.panel.hidden
    this.panel.hidden = byId('library-backdrop').hidden = !visible
    this.toggle.setAttribute('aria-expanded', String(visible))
    if (visible && wasHidden) byId(this.mode === 'folder' ? 'show-folders' : 'show-recents').focus()
    else if (!visible) this.toggle.focus({ preventScroll: true })
  }

  switchView(mode) {
    this.mode = mode
    byId('folder-view').hidden = mode !== 'folder'
    byId('recent-view').hidden = mode !== 'recent'
    byId('show-folders').setAttribute('aria-pressed', String(mode === 'folder'))
    byId('show-recents').setAttribute('aria-pressed', String(mode === 'recent'))
    this.message()
    this.show(true)
  }

  async choose() {
    try {
      const folder = await pickFolder(this.recent.entries)
      if (folder) await this.displayFolder(folder)
    } catch (error) { this.show(true); this.message(`无法打开文件夹：${error.message ?? error}`) }
  }

  async displayFolder(folder, remember = true) {
    if (!folder) return
    if (this.root?.key !== folder.key) this.expanded.clear()
    this.root = folder
    this.switchView('folder')
    const name = byId('folder-name')
    name.textContent = folder.name
    name.title = folder.location
    name.hidden = byId('refresh-folder').hidden = false
    const tree = element('ul', 'folder-entries')
    tree.setAttribute('aria-label', folder.name)
    byId('folder-tree').replaceChildren(tree)
    const loaded = this.fillDirectory(folder, tree)
    if (remember) this.recent.remember(folder, loaded)
    return loaded
  }

  async fillDirectory(folder, list) {
    list.replaceChildren(element('li', 'library-hint', '正在读取…'))
    try {
      const entries = await listChildren(folder)
      if (!list.isConnected) return false
      entries.sort((a, b) => Number(b.folder) - Number(a.folder) || compare.compare(a.name, b.name))
      list.replaceChildren()
      let shown = 0
      const batch = () => {
        const chunk = document.createDocumentFragment()
        for (const entry of entries.slice(shown, shown + 250)) chunk.append(this.treeRow(entry))
        shown += chunk.childElementCount
        if (shown < entries.length) {
          const more = element('li')
          more.append(button(`显示更多（剩余 ${entries.length - shown} 项）`, () => { more.remove(); batch() }))
          chunk.append(more)
        }
        list.append(chunk)
      }
      if (entries.length) batch()
      else list.append(element('li', 'library-hint', '空文件夹'))
      return true
    } catch (error) {
      const row = element('li', 'library-hint', `无法读取：${error.message ?? error}`)
      row.append(button('重试', () => this.fillDirectory(folder, list)))
      list.replaceChildren(row)
      return false
    }
  }

  treeRow(item) {
    const row = element('li')
    const label = item.folder ? element('summary', 'file-row') : button('', () => this.open(item))
    label.className = 'file-row'
    label.title = item.location
    label.append(icon(item.folder), element('span', 'entry-name', item.name))
    if (item.folder) {
      const details = element('details'), children = element('ul', 'folder-entries')
      details.append(label, children)
      details.ontoggle = () => {
        if (details.open) {
          this.expanded.add(item.key)
          if (!children.childElementCount) this.fillDirectory(item, children)
        } else this.expanded.delete(item.key)
      }
      details.open = this.expanded.has(item.key)
      row.append(details)
    } else {
      label.dataset.fileKey = item.key
      if (this.activeKey === item.key) label.setAttribute('aria-current', 'page')
      row.append(label)
    }
    return row
  }

  navigateTree(event) {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    const row = event.target.closest('.file-row')
    if (!row) return
    const details = row.closest('details')
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
      const rows = [...byId('folder-tree').querySelectorAll('.file-row')].filter(el => el.getClientRects().length)
      const i = rows.indexOf(row)
      const next = { ArrowDown: Math.min(i + 1, rows.length - 1), ArrowUp: Math.max(i - 1, 0), Home: 0, End: rows.length - 1 }
      rows[next[event.key]]?.focus()
    } else if (event.key === 'ArrowLeft' && details) {
      if (row === details.firstElementChild && details.open) details.open = false
      else (row === details.firstElementChild ? details.parentElement.closest('details') : details)?.firstElementChild.focus()
    } else if (event.key === 'ArrowRight' && row.tagName === 'SUMMARY') {
      if (details.open) details.querySelector('ul .file-row')?.focus()
      else details.open = true
    } else return
    event.preventDefault()
  }

  async open(item, recent = false) {
    this.message()
    try {
      if (recent) item = await this.recent.restore(item, text => this.message(text))
      if (!item) return
      if (item.folder) return await this.displayFolder(item)
      const opened = await this.openDocument(item)
      if (opened) {
        this.message()
        if (matchMedia('(max-width: 680px)').matches) this.show(false)
      }
    } catch (error) { this.message(`无法打开「${item?.name}」：${error.message ?? error}`) }
  }

  setCurrent(key) {
    if (this.activeKey === key) return
    this.activeKey = key
    for (const row of this.panel.querySelectorAll('[data-file-key]')) {
      if (row.dataset.fileKey === key) row.setAttribute('aria-current', 'page')
      else row.removeAttribute('aria-current')
    }
  }

  drawRecents(entries) {
    byId('recent-count').textContent = `${entries.length} 项`
    byId('clear-recents').disabled = !entries.length
    const list = byId('recent-list')
    const rows = entries.map(item => {
      const row = element('div', 'recent-entry')
      const open = button('', () => this.open(item, true), item.location)
      open.className = 'file-row recent-open'
      open.dataset.fileKey = item.key
      open.setAttribute('aria-label', message('打开 {0}', item.name))
      if (item.key === this.activeKey) open.setAttribute('aria-current', 'page')
      const text = element('span', 'recent-label')
      text.append(element('span', 'entry-name', item.name))
      if (item.location !== item.name) text.append(element('small', 'entry-path', item.location))
      open.append(icon(item.folder), text)
      const remove = button('', () => this.recent.forget(item), message('移除 {0}', item.name))
      remove.className = 'close-tab remove-recent'
      remove.append(svgIcon('M6 6l12 12M18 6 6 18', 13))
      remove.setAttribute('aria-label', remove.title)
      row.append(open, remove)
      return row
    })
    list.replaceChildren(...rows)
    if (!rows.length) list.append(element('p', 'library-hint', '暂无打开记录'))
  }
}
