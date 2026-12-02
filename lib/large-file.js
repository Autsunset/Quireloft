import { codeExtensions, decodeText, encodeDoc, encodeString } from './text.js'

export function needsPages(ext, size, firstBytes) {
  if (size > (codeExtensions.has(ext) ? 16 : 4) * 1024 ** 2) return true
  if (size < 128 * 1024) return false
  return !firstBytes.includes(10) && !firstBytes.includes(13)
}

export class LargeFile {
  pages = []
  patches = new Map()
  saved = new Map()
  dirtyPages = new Set()
  page = 0
  offset = 0
  done = false
  searchId = 0
  ending = '\n'
  mixed = false

  constructor(source, onIndex, csv, encoding) {
    this.source = source
    this.encoding = encoding
    this.checked = new Promise(resolve => { this.finishCheck = resolve })
    this.worker = new Worker(new URL('./page-worker.js', import.meta.url), { type: 'module' })
    this.worker.onmessage = async ({ data }) => {
      if (data.type === 'read') {
        try {
          const bytes = await source.read(data.start, data.end)
          this.worker.postMessage({ type: 'bytes', id: data.id, bytes }, [bytes.buffer])
        } catch (error) {
          this.worker.postMessage({ type: 'bytes', id: data.id, error: String(error.message ?? error) })
        }
      } else if (data.type === 'index') {
        this.pages.push(...data.pages)
        this.offset = data.offset
        this.done = data.done
        if (data.done) this.finishCheck(true)
        this.mixed = data.mixed
        this.lines = data.lines
        if (data.ending) this.ending = data.ending
        onIndex()
      } else if (data.type === 'match' && data.id === this.searchId) {
        if (data.error) this.pendingSearch?.reject(Error(data.error))
        else this.pendingSearch?.resolve(data.match ?? null)
        this.pendingSearch = null
      } else if (data.type === 'error') {
        this.error = data.error
        this.finishCheck(false)
        onIndex()
      }
    }
    this.worker.onerror = event => {
      this.error = event.message || '后台读取失败。'
      this.finishCheck(false)
      onIndex()
    }
    this.worker.postMessage({ type: 'start', size: source.size, file: source.file, csv, encoding })
  }

  async loadPage(index) {
    const chunk = this.pages[index]
    const bytes = await this.source.read(chunk.start, chunk.end)
    return decodeText(bytes, index === 0, this.encoding)
  }

  change(index, doc, original) {
    if (doc.eq(original)) this.patches.delete(index)
    else this.patches.set(index, doc)
    if (doc.eq(this.saved.get(index) ?? original)) this.dirtyPages.delete(index)
    else this.dirtyPages.add(index)
  }

  markSaved(snapshot) {
    this.saved = snapshot
    this.dirtyPages.clear()
    for (const key of new Set([...snapshot.keys(), ...this.patches.keys()])) {
      const current = this.patches.get(key), saved = snapshot.get(key)
      if (current !== saved && (!current || !saved || !current.eq(saved))) this.dirtyPages.add(key)
    }
  }

  // Unedited intervals reference the original file, including its exact line endings.
  async *parts(snapshot, target, legacyEncoder) {
    if (this.error || !this.done) throw Error(this.error || '正在校验文件，完成后即可保存。')
    const convert = this.encoding !== target.encoding || this.ending !== target.ending || this.mixed !== target.mixed
    const indices = convert ? this.pages.keys() : [...snapshot.keys()].sort((a, b) => a - b)
    let offset = 0
    for (const index of indices) {
      const { start, end } = this.pages[index]
      if (start > offset) yield { start: offset, end: start }
      const doc = snapshot.get(index)
      if (doc) {
        const original = target.mixed ? await this.loadPage(index) : ''
        yield await encodeDoc(doc, target, index === 0, legacyEncoder, original)
      } else {
        const original = await this.loadPage(index)
        const text = target.mixed ? original : original.replace(/\r\n|\r|\n/g, target.ending)
        yield await encodeString(text, target.encoding, index === 0, legacyEncoder)
      }
      offset = end
    }
    if (offset < this.source.size) yield { start: offset, end: this.source.size }
  }

  find(query) {
    this.pendingSearch?.resolve(null)
    const id = ++this.searchId
    const edits = new Map([...this.patches].map(([key, doc]) => [key, doc.toString()]))
    const promise = new Promise((resolve, reject) => { this.pendingSearch = { resolve, reject } })
    this.worker.postMessage({ type: 'find', query, edits, id })
    return promise
  }

  destroy() {
    this.finishCheck(false)
    this.pendingSearch?.resolve(null)
    this.worker.terminate()
  }
}
