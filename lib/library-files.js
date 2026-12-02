import { ui, message } from './locale.js'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { desktop, pathKey } from './files.js'
import { fileName } from './text.js'

export function nativeItem(path, folder = false) {
  return { path, key: pathKey(path), name: fileName(path.replace(/[\\/]+$/, '')) || path, location: path, folder }
}

export function browserFile(file) {
  const location = file.webkitRelativePath || file.name
  const key = JSON.stringify([location, file.size, file.lastModified])
  return { key, name: file.name, location, file, folder: false }
}

function handleItem(handle, key, location) {
  return { key, name: handle.name, location, handle, folder: handle.kind === 'directory' }
}

// Directory inputs expose paths relative to the selected folder and File objects
// backed by the browser. Building the fallback tree does not read file contents.
export function inputFolder(files, key = crypto.randomUUID()) {
  if (!files.length) return null
  const name = files[0].webkitRelativePath.split('/')[0]
  const root = { key, name, location: name, folder: true, children: new Map() }
  for (const file of files) {
    const parts = file.webkitRelativePath.split('/').slice(1)
    let parent = root
    for (const part of parts.slice(0, -1)) {
      if (!parent.children.has(part)) {
        parent.children.set(part, {
          key: `${parent.key}/${part}`, name: part, location: `${parent.location}/${part}`,
          folder: true, children: new Map(),
        })
      }
      parent = parent.children.get(part)
    }
    parent.children.set(file.name, { ...browserFile(file), key: `${parent.key}/${file.name}` })
  }
  return root
}

export function inputSelection(folder) {
  const picker = document.createElement('input')
  picker.type = 'file'
  picker.webkitdirectory = folder
  return new Promise(resolve => {
    picker.oncancel = () => resolve([])
    picker.onchange = () => resolve([...picker.files])
    picker.click()
  })
}

export async function pickFolder(known = []) {
  if (desktop) {
    const path = await open({ directory: true, multiple: false, recursive: true, title: ui('打开文件夹') })
    return path ? nativeItem(path, true) : null
  }
  if (!window.showDirectoryPicker) return inputFolder(await inputSelection(true))
  try {
    const handle = await window.showDirectoryPicker({ mode: 'read' })
    for (const item of known) {
      if (item.folder && item.handle && await handle.isSameEntry(item.handle)) return item
    }
    return handleItem(handle, crypto.randomUUID(), handle.name)
  } catch (error) {
    if (error.name === 'AbortError') return null
    throw error
  }
}

export async function listChildren(item) {
  if (item.path) {
    const entries = await invoke('list_directory', { path: item.path })
    return entries.map(({ path, folder }) => nativeItem(path, folder))
  }
  if (item.children) return [...item.children.values()]
  if (item.dropped) {
    const reader = item.dropped.createReader(), result = []
    for (;;) {
      const batch = await new Promise((ok, fail) => reader.readEntries(ok, fail))
      if (!batch.length) return result
      result.push(...batch.map(child => droppedItem(child, `${item.key}/${child.name}`, `${item.location}/${child.name}`)))
    }
  }
  const children = []
  for await (const handle of item.handle.values()) {
    children.push(handleItem(handle, `${item.key}/${handle.name}`, `${item.location}/${handle.name}`))
  }
  return children
}

function droppedItem(entry, key, location) {
  const item = { key, name: entry.name, location, folder: entry.isDirectory }
  if (entry.isDirectory) item.dropped = entry
  else item.getFile = () => new Promise((ok, fail) => entry.file(ok, fail))
  return item
}

export async function droppedItems(data) {
  const items = [...data.items].filter(item => item.kind === 'file')
  if (!items.length) return [...data.files]
  return Promise.all(items.map(async item => {
    const entry = item.webkitGetAsEntry?.()
    if (!entry?.isDirectory) return browserFile(item.getAsFile())
    const handle = await item.getAsFileSystemHandle?.()
    return handle ? handleItem(handle, crypto.randomUUID(), handle.name)
      : droppedItem(entry, crypto.randomUUID(), entry.name)
  }))
}

const browserLimit = 30
let database
function browserHistory(change) {
  database ??= new Promise((resolve, reject) => {
    const request = indexedDB.open('quireloft-history', 1)
    request.onupgradeneeded = () => request.result.createObjectStore('recent')
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  }).catch(error => { database = null; throw error })
  return database.then(db => new Promise((resolve, reject) => {
    const tx = db.transaction('recent', change ? 'readwrite' : 'readonly')
    const store = tx.objectStore('recent')
    const get = store.get('entries')
    let entries
    get.onsuccess = () => {
      entries = get.result ?? []
      if (change) {
        entries = change(entries)
        store.put(entries, 'entries')
      }
    }
    tx.oncomplete = () => resolve(entries)
    tx.onabort = () => reject(tx.error || Error('无法读取或保存最近打开记录。'))
  }))
}

export class RecentItems {
  entries = []
  live = new Map()
  pending = Promise.resolve()

  constructor(update, report) {
    this.update = update
    this.report = report
  }

  // Queue changes in opening order even when a large PDF finishes after a small note.
  change(operation) {
    this.pending = this.pending.then(async () => {
      const rows = await operation()
      if (!rows) return
      this.entries = desktop ? rows.map(row => nativeItem(row.path, row.folder)) : rows
      for (const key of this.live.keys()) {
        if (!this.entries.some(item => item.key === key)) this.live.delete(key)
      }
      this.update(this.entries)
    }).catch(error => this.report(`最近打开：${error.message ?? error}`))
    return this.pending
  }

  refresh() {
    return this.change(() => desktop ? invoke('recent_entries') : browserHistory())
  }

  remember(item, ready = true) {
    return this.change(async () => {
      if (!await ready) return
      if (desktop) return invoke('remember_entry', { entry: { path: item.path, folder: item.folder } })
      const { key, name, location, folder, handle } = item
      const rows = await browserHistory(old =>
        [{ key, name, location, folder, handle }, ...old.filter(row => row.key !== key)].slice(0, browserLimit))
      this.live.set(key, item)
      return rows
    })
  }

  forget(item) {
    return this.change(() => desktop ? invoke('forget_recent', { path: item?.path ?? null })
      : browserHistory(old => item ? old.filter(row => row.key !== item.key) : []))
  }

  async restore(item, notify) {
    if (desktop) {
      const { path, folder } = await invoke('restore_recent', { path: item.path })
      return nativeItem(path, folder)
    }
    if (item.handle) {
      if (await item.handle.requestPermission({ mode: 'read' }) !== 'granted') throw Error('未获得读取权限。')
      return item
    }
    if (this.live.has(item.key)) return this.live.get(item.key)
    notify(message('请重新选择「{0}」，以允许浏览器读取原件。', item.name))
    const files = await inputSelection(item.folder)
    if (!files.length) return null
    const selected = item.folder ? inputFolder(files, item.key) : { ...item, name: files[0].name, file: files[0] }
    if (selected.name !== item.name) throw Error(message('请选择原来的「{0}」。', item.name))
    return selected
  }
}
