import { PageIndex } from './page-index.js'
import { codec, decodeText } from './text.js'
import init, { TextSearch } from './engine/quireloft_text.js'
import moduleUrl from './engine/quireloft_text_bg.wasm?url'

let file, size, csv, encoding, searchId = 0, nextRead = 0
const pending = new Map()
const pages = []

async function read(start, end) {
  if (file) return new Uint8Array(await file.slice(start, end).arrayBuffer())
  const id = ++nextRead
  const promise = new Promise((resolve, reject) => pending.set(id, { resolve, reject }))
  self.postMessage({ type: 'read', id, start, end })
  return promise
}

async function indexFile() {
  const decoder = new TextDecoder(codec(encoding), { fatal: true })
  await init({ module_or_path: moduleUrl })
  const builder = new PageIndex(csv, encoding)
  try {
    for (let offset = 0; offset < size;) {
      const end = Math.min(size, offset + (offset ? 1024 * 1024 : 256 * 1024))
      const bytes = await read(offset, end)
      if (bytes.length !== end - offset) throw Error('读取长度发生变化，请重新打开文件。')
      let text
      try { text = decoder.decode(bytes, { stream: end < size }) } catch { throw Error(`文件含有无效的 ${codec(encoding).toUpperCase()} 字节。`) }
      if (text.includes('\0')) throw Error('文件含有空字符，无法作为文本打开。')
      const batch = builder.push(bytes)
      offset = end
      if (offset === size) batch.push(builder.finish())
      pages.push(...batch)
      self.postMessage({ type: 'index', pages: batch, offset, done: end === size, ending: builder.ending, mixed: builder.mixed, lines: builder.line })
    }
  } finally {
    builder.close()
  }
}

function codeUnits(text) {
  const units = new Uint16Array(text.length)
  for (let i = 0; i < units.length; i++) units[i] = text.charCodeAt(i)
  return units
}

async function findAll(query, edits, id) {
  if (!query || !pages.length) return []
  const search = new TextSearch(codeUnits(query)), groups = []
  const utf8 = codec(encoding) === 'utf-8'
  try {
    for (let p = 0; p < pages.length; p++) {
      if (id !== searchId) return []
      const { start, end } = pages[p]
      const edit = edits.get(p)
      let matches
      if (edit === undefined && utf8) {
        matches = search.push_utf8(await read(start, end), p === 0)
      } else {
        const text = edit ?? decodeText(await read(start, end), p === 0, encoding).replace(/\r\n?/g, '\n')
        // The UTF-8 WASM string bridge would replace isolated surrogates in edits.
        matches = edit !== undefined && /[\uD800-\uDFFF]/u.test(text)
          ? search.push_units(codeUnits(text))
          : search.push(text, text.length)
      }
      groups.push({ page: p, offsets: [], length: search.page_length })
      for (let i = 0; i < matches.length; i += 2) groups[matches[i]].offsets.push(matches[i + 1])
    }
  } finally {
    search.free()
  }
  return groups.filter(g => g.offsets.length).map(g => ({ ...g, offsets: Uint32Array.from(g.offsets) }))
}

self.onmessage = async ({ data }) => {
  if (data.type === 'bytes') {
    const request = pending.get(data.id)
    pending.delete(data.id)
    if (data.error) request?.reject(Error(data.error))
    else request?.resolve(data.bytes)
    return
  }
  if (data.type === 'start') {
    file = data.file
    size = data.size
    csv = data.csv
    encoding = data.encoding
    try { await indexFile() } catch (error) { self.postMessage({ type: 'error', error: error.message }) }
    return
  }
  if (data.type === 'find') {
    const { query, edits, id }=data
    searchId=id
    try {
      const match=await findAll(query,edits,id)
      if(id===searchId)self.postMessage({type:'match',id,match},match.map(g=>g.offsets.buffer))
    } catch (error) {
      if (id === searchId) self.postMessage({ type: 'match', id, error: error.message })
    }
  }
}
