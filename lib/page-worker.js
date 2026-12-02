import { PageIndex } from './page-index.js'
import { codec, decodeText } from './text.js'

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
  const builder = new PageIndex(csv, encoding)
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
}

// Keep offsets per block and carry a query-length suffix across block boundaries.
async function findAll(query, edits, id) {
  const starts=[], groups=[]
  let tail='', offset=0, next=0
  for(let p=0;p<pages.length;p++) {
    if(id!==searchId) return []
    const {start,end}=pages[p]
    const text=edits.get(p) ?? decodeText(await read(start,end),p===0,encoding).replace(/\r\n?/g,'\n')
    starts.push(offset); groups.push({page:p,offsets:[]})
    const joined=tail+text, base=offset-tail.length
    for(let at=joined.indexOf(query,Math.max(0,next-base));at!==-1;at=joined.indexOf(query,next-base)) {
      const absolute=at+base
      let owner=p
      while(owner>0 && starts[owner]>absolute)owner--
      groups[owner].offsets.push(absolute-starts[owner]); next=absolute+query.length
    }
    offset+=text.length; tail=query.length>1?joined.slice(1-query.length):''
  }
  return groups.filter(g=>g.offsets.length).map(g=>({...g,offsets:Uint32Array.from(g.offsets),length:(starts[g.page+1]??offset)-starts[g.page]}))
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
